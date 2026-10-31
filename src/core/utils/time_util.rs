//! Port of `es-core/src/utils/TimeUtil.{h,cpp}` (`Utils::Time`).
//!
//! Local time conversions go through the C library (`mktime`,
//! `localtime_r`, `strftime`) exactly like ES, so time zones, DST and the
//! normalization of out-of-range fields behave the same. ES never calls
//! `setlocale`, so `strftime` runs in the "C" locale here too.
//!
//! [`TimeT`] is 64-bit; on targets whose C `time_t` is 32-bit (the `libc`
//! crate's view of 32-bit musl/glibc) values are truncated when crossing
//! into C, which is what ES compiled for those targets does.

use std::ffi::CString;
use std::sync::OnceLock;

/// `time_t`.
pub type TimeT = i64;

/// `NOT_A_DATE_TIME`.
pub const NOT_A_DATE_TIME: TimeT = 0;

/// `BLANK_DATE`: 1970-01-02 00:00 local time. ES computes it once at
/// static initialization (`blankDate()`); it is computed on first use here.
pub fn blank_date() -> TimeT {
    static BLANK_DATE: OnceLock<TimeT> = OnceLock::new();
    *BLANK_DATE.get_or_init(|| {
        // 1970-01-02
        let mut time_struct = Tm {
            tm_mday: 2,
            tm_year: 70,
            tm_isdst: -1,
            ..Tm::default()
        };
        mktime(&mut time_struct)
    })
}

/// `struct tm` fields ES uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tm {
    pub tm_sec: i32,
    pub tm_min: i32,
    pub tm_hour: i32,
    pub tm_mday: i32,
    pub tm_mon: i32,
    pub tm_year: i32,
    pub tm_wday: i32,
    pub tm_yday: i32,
    pub tm_isdst: i32,
}

impl Tm {
    /// `{ 0, 0, 0, 1, 0, 0, 0, 0, -1 }`, the initial value ES uses for
    /// parsing and for an empty `DateTime`.
    const fn initial() -> Self {
        Self {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 1,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: -1,
        }
    }

    fn to_libc(self) -> libc::tm {
        // SAFETY: `libc::tm` is plain data (integers and a nullable
        // pointer); all-zero is a valid value.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        tm.tm_sec = self.tm_sec;
        tm.tm_min = self.tm_min;
        tm.tm_hour = self.tm_hour;
        tm.tm_mday = self.tm_mday;
        tm.tm_mon = self.tm_mon;
        tm.tm_year = self.tm_year;
        tm.tm_wday = self.tm_wday;
        tm.tm_yday = self.tm_yday;
        tm.tm_isdst = self.tm_isdst;
        tm
    }

    fn from_libc(tm: &libc::tm) -> Self {
        Self {
            tm_sec: tm.tm_sec,
            tm_min: tm.tm_min,
            tm_hour: tm.tm_hour,
            tm_mday: tm.tm_mday,
            tm_mon: tm.tm_mon,
            tm_year: tm.tm_year,
            tm_wday: tm.tm_wday,
            tm_yday: tm.tm_yday,
            tm_isdst: tm.tm_isdst,
        }
    }
}

/// C `mktime`: normalizes `tm` in place and returns the time (`-1` on
/// error).
fn mktime(tm: &mut Tm) -> TimeT {
    let mut c = tm.to_libc();
    // SAFETY: `c` is a valid, exclusively borrowed `struct tm`.
    let time = unsafe { libc::mktime(&mut c) };
    *tm = Tm::from_libc(&c);
    time as TimeT
}

/// C `localtime` (reentrant variant). ES dereferences the result without a
/// check; an unrepresentable time gives a zeroed struct here.
// `libc::time_t` is flagged deprecated on 32-bit musl (it is 32-bit there;
// musl keeps the 32-bit `localtime_r`/`mktime` symbols for that ABI).
#[allow(deprecated)]
fn localtime(time: TimeT) -> libc::tm {
    let t = time as libc::time_t;
    // SAFETY: all-zero is a valid `struct tm`; both pointers are valid.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    }
}

/// `Utils::Time::DateTime`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateTime {
    time: TimeT,
    time_struct: Tm,
    iso_string: String,
}

impl DateTime {
    /// `DateTime()`: time 0 with an "empty" ISO string.
    pub fn new() -> Self {
        Self {
            time: 0,
            time_struct: Tm::initial(),
            iso_string: "00000000T000000".to_owned(),
        }
    }

    /// `DateTime(const time_t&)`.
    pub fn from_time(time: TimeT) -> Self {
        let mut dt = Self::new();
        dt.set_time(time);
        dt
    }

    /// `DateTime(const tm&)`.
    pub fn from_tm(tm: &Tm) -> Self {
        let mut dt = Self::new();
        dt.set_time_struct(tm);
        dt
    }

    /// `DateTime(const std::string&)`.
    pub fn from_iso_string(iso: &str) -> Self {
        let mut dt = Self::new();
        dt.set_iso_string(iso);
        dt
    }

    /// `setTime`: negative times are clamped to 0.
    pub fn set_time(&mut self, time: TimeT) {
        self.time = if time < 0 { 0 } else { time };
        self.time_struct = Tm::from_libc(&localtime(self.time));
        self.iso_string = time_to_string(self.time, DEFAULT_FORMAT);
    }

    pub fn get_time(&self) -> TimeT {
        self.time
    }

    /// `setTimeStruct`. (ES casts away `const` and lets `mktime` normalize
    /// the caller's struct; here a copy is normalized.)
    pub fn set_time_struct(&mut self, tm: &Tm) {
        let mut tm = *tm;
        self.set_time(mktime(&mut tm));
    }

    pub fn get_time_struct(&self) -> &Tm {
        &self.time_struct
    }

    /// `setIsoString`.
    pub fn set_iso_string(&mut self, iso: &str) {
        self.set_time(string_to_time(iso, DEFAULT_FORMAT));
    }

    pub fn get_iso_string(&self) -> &str {
        &self.iso_string
    }
}

impl Default for DateTime {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialOrd for DateTime {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.time.partial_cmp(&other.time)
    }
}

/// `operator time_t()`.
impl From<&DateTime> for TimeT {
    fn from(dt: &DateTime) -> Self {
        dt.time
    }
}

/// `Utils::Time::Duration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Duration {
    pub total_seconds: u32,
    pub days: u32,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
}

impl Duration {
    /// `Duration(const time_t&)`.
    pub fn new(time: TimeT) -> Self {
        let total_seconds = time as u32;
        Self {
            total_seconds,
            days: (total_seconds - (total_seconds % (60 * 60 * 24))) / (60 * 60 * 24),
            hours: ((total_seconds % (60 * 60 * 24)) - (total_seconds % (60 * 60))) / (60 * 60),
            minutes: ((total_seconds % (60 * 60)) - (total_seconds % 60)) / 60,
            seconds: total_seconds % 60,
        }
    }

    pub fn get_days(&self) -> u32 {
        self.days
    }
    pub fn get_hours(&self) -> u32 {
        self.hours
    }
    pub fn get_minutes(&self) -> u32 {
        self.minutes
    }
    pub fn get_seconds(&self) -> u32 {
        self.seconds
    }
}

/// The default format of `stringToTime` / `timeToString`.
pub const DEFAULT_FORMAT: &str = "%Y%m%dT%H%M%S";

/// `now`.
pub fn now() -> TimeT {
    // SAFETY: `time(NULL)` only returns the current time.
    unsafe { libc::time(std::ptr::null_mut()) as TimeT }
}

/// `stringToTime(string, format = "%Y%m%dT%H%M%S")`: parses `%Y %m %d %H
/// %M %S` (fixed width) and skips one character of `string` for every
/// other format character. Local time, through `mktime`.
///
/// ES quirks, kept:
/// * literal format characters skip a string character without checking
///   it, and do not count in the "parsed" length, so the length checks lag
///   behind; reads past the end see `'\0'` (`'\0' - '0' = -48`, then
///   normalized by `mktime`);
/// * a field whose width does not fit the remaining length is left at its
///   initial value but still counted;
/// * `%Y` below 1900 is taken as years since 1900, `%m` of `00` stays 0;
/// * unknown `%` specifiers consume nothing.
///
/// Digits are read as unsigned bytes (ES on ARM, where `char` is unsigned).
pub fn string_to_time(string: &str, format: &str) -> TimeT {
    let sb = string.as_bytes();
    let fb = format.as_bytes();
    let at = |b: &[u8], i: usize| -> i32 { b.get(i).copied().unwrap_or(0) as i32 };
    let mut s = 0usize;
    let mut f = 0usize;
    let mut time_struct = Tm::initial();
    let mut parsed_chars = 0usize;

    if string == "not-a-date-time" {
        return mktime(&mut time_struct);
    }

    let digit = |s: &mut usize| -> i32 {
        let d = at(sb, *s) - '0' as i32;
        *s += 1;
        d
    };

    while at(fb, f) != 0 && parsed_chars < sb.len() {
        if at(fb, f) == '%' as i32 {
            f += 1;
            let spec = at(fb, f);
            f += 1;

            match u8::try_from(spec).unwrap_or(0) {
                b'Y' => {
                    // The year [1970,xxxx]
                    if parsed_chars + 4 <= sb.len() {
                        time_struct.tm_year = digit(&mut s) * 1000;
                        time_struct.tm_year += digit(&mut s) * 100;
                        time_struct.tm_year += digit(&mut s) * 10;
                        time_struct.tm_year += digit(&mut s);
                        if time_struct.tm_year >= 1900 {
                            time_struct.tm_year -= 1900;
                        }
                    }

                    parsed_chars += 4;
                }
                b'm' => {
                    // The month number [01,12]
                    if parsed_chars + 2 <= sb.len() {
                        time_struct.tm_mon = digit(&mut s) * 10;
                        time_struct.tm_mon += digit(&mut s);
                        if time_struct.tm_mon >= 1 {
                            time_struct.tm_mon -= 1;
                        }
                    }

                    parsed_chars += 2;
                }
                b'd' => {
                    // The day of the month [01,31]
                    if parsed_chars + 2 <= sb.len() {
                        time_struct.tm_mday = digit(&mut s) * 10;
                        time_struct.tm_mday += digit(&mut s);
                    }

                    parsed_chars += 2;
                }
                b'H' => {
                    // The hour (24-hour clock) [00,23]
                    if parsed_chars + 2 <= sb.len() {
                        time_struct.tm_hour = digit(&mut s) * 10;
                        time_struct.tm_hour += digit(&mut s);
                    }

                    parsed_chars += 2;
                }
                b'M' => {
                    // The minute [00,59]
                    if parsed_chars + 2 <= sb.len() {
                        time_struct.tm_min = digit(&mut s) * 10;
                        time_struct.tm_min += digit(&mut s);
                    }

                    parsed_chars += 2;
                }
                b'S' => {
                    // The second [00,59]
                    if parsed_chars + 2 <= sb.len() {
                        time_struct.tm_sec = digit(&mut s) * 10;
                        time_struct.tm_sec += digit(&mut s);
                    }

                    parsed_chars += 2;
                }
                _ => {}
            }
        } else {
            s += 1;
            f += 1;
        }
    }

    mktime(&mut time_struct)
}

/// `timeToString(time, format = "%Y%m%dT%H%M%S")`: C `strftime` of the
/// local time into a 256 byte buffer; `""` when it does not fit (or the
/// result is empty).
pub fn time_to_string(time: TimeT, format: &str) -> String {
    let time_struct = localtime(time);
    let mut buf = [0u8; 256];
    // `c_str()`: the format ends at its first NUL
    let format = format.split('\0').next().unwrap_or("");
    let Ok(c_format) = CString::new(format) else {
        return String::new();
    };

    // Use strftime to format the string
    // SAFETY: `buf` is writable for its length, `c_format` is NUL
    // terminated and `time_struct` is a valid `struct tm`.
    let len = unsafe {
        libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c_format.as_ptr(),
            &time_struct,
        )
    };
    if len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(&buf[..len]).into_owned()
    }
}

/// `daysInMonth(year, month)`: `month` is 1-based (day 0 of the next month,
/// normalized by `mktime`).
pub fn days_in_month(year: i32, month: i32) -> i32 {
    let mut time_struct = Tm {
        tm_mday: 0,
        tm_mon: month,
        tm_year: year - 1900,
        tm_isdst: -1,
        ..Tm::default()
    };
    mktime(&mut time_struct);

    time_struct.tm_mday
}

/// `daysInYear(year)`: day 0 of the next year, normalized by `mktime`.
pub fn days_in_year(year: i32) -> i32 {
    let mut time_struct = Tm {
        tm_mday: 0,
        tm_mon: 0,
        tm_year: year - 1900 + 1,
        tm_isdst: -1,
        ..Tm::default()
    };
    mktime(&mut time_struct);

    time_struct.tm_yday + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_round_trip() {
        for iso in [
            "19920101T000000",
            "20201231T235959",
            "19700102T120000",
            "20380119T031408",
            "20400229T101010",
        ] {
            let t = string_to_time(iso, DEFAULT_FORMAT);
            assert_eq!(time_to_string(t, DEFAULT_FORMAT), iso);
            let dt = DateTime::from_iso_string(iso);
            assert_eq!(dt.get_iso_string(), iso);
            assert_eq!(dt.get_time(), t);
            assert_eq!(DateTime::from_time(t), dt);
            assert_eq!(DateTime::from_tm(dt.get_time_struct()), dt);
        }
    }

    #[test]
    fn formats() {
        let t = string_to_time("1994-03-07", "%Y-%m-%d");
        assert_eq!(time_to_string(t, DEFAULT_FORMAT), "19940307T000000");
        assert_eq!(time_to_string(t, "%m/%d/%Y"), "03/07/1994");
        assert_eq!(time_to_string(t, "%Y"), "1994");
        assert_eq!(time_to_string(t, "%b %d"), "Mar 07");
        assert_eq!(time_to_string(t, ""), "");
        let y = string_to_time("1994", "%Y");
        assert_eq!(time_to_string(y, DEFAULT_FORMAT), "19940101T000000");
        // too long for the 256 byte buffer
        assert_eq!(time_to_string(t, &"x".repeat(300)), "");
    }

    #[test]
    fn parsing_quirks() {
        // the second month digit is read past the end ('\0' - '0' = -48)
        let t = string_to_time("2020-0", "%Y-%m-%d");
        assert_eq!(time_to_string(t, "%Y%m%d"), "20160101");
        // fields that do not fit are skipped, month "00" stays January
        let t = string_to_time("199400", "%Y%m%d");
        assert_eq!(time_to_string(t, "%Y%m%d"), "19940101");
        // two digit years are years since 1900
        let t = string_to_time("0095", "%Y");
        assert_eq!(time_to_string(t, "%Y"), "1995");
        // literal format characters are not checked
        let a = string_to_time("2001x02x03", "%Y-%m-%d");
        assert_eq!(time_to_string(a, "%Y%m%d"), "20010203");
        // empty string: the initial struct (1900-01-01)
        assert_eq!(
            string_to_time("", DEFAULT_FORMAT),
            string_to_time("not-a-date-time", DEFAULT_FORMAT)
        );
        // a negative time is clamped by DateTime
        assert_eq!(DateTime::from_iso_string("not-a-date-time").get_time(), 0);
    }

    #[test]
    fn blank_and_empty() {
        assert_eq!(time_to_string(blank_date(), "%Y%m%d"), "19700102");
        let dt = DateTime::new();
        assert_eq!(dt.get_time(), NOT_A_DATE_TIME);
        assert_eq!(dt.get_iso_string(), "00000000T000000");
        assert_eq!(dt.get_time_struct().tm_mday, 1);
        assert!(DateTime::from_time(10) < DateTime::from_time(20));
    }

    #[test]
    fn days() {
        assert_eq!(days_in_month(2020, 2), 29);
        assert_eq!(days_in_month(2021, 2), 28);
        assert_eq!(days_in_month(2021, 1), 31);
        assert_eq!(days_in_month(2021, 4), 30);
        assert_eq!(days_in_month(2021, 12), 31);
        assert_eq!(days_in_year(2020), 366);
        assert_eq!(days_in_year(2021), 365);
        assert_eq!(days_in_year(1900), 365);
    }

    #[test]
    fn duration() {
        let d = Duration::new(2 * 86400 + 3 * 3600 + 4 * 60 + 5);
        assert_eq!(
            (
                d.get_days(),
                d.get_hours(),
                d.get_minutes(),
                d.get_seconds()
            ),
            (2, 3, 4, 5)
        );
        assert_eq!(d.total_seconds, 183845);
        assert!(now() > 1_600_000_000);
    }
}
