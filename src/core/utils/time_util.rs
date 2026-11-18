//! Port of `es-core/src/utils/TimeUtil.{h,cpp}` (`Utils::Time`).
//!
//! Local time conversions go through the C library (`mktime`,
//! `localtime_r`) exactly like ES, so time zones, DST and the
//! normalization of out-of-range fields behave the same. Formatting is
//! glibc's `strftime` in the "C" locale (ES never calls `setlocale`),
//! reimplemented here so the musl builds print what ES prints.
//!
//! [`TimeT`] is 64-bit; on targets whose C `time_t` is 32-bit (the `libc`
//! crate's view of 32-bit musl/glibc) values are truncated when crossing
//! into C, which is what ES compiled for those targets does.
//!
//! The C library's time zone is shared by every thread, and on musl a
//! zone change goes through the `TZ` variable, which `localtime_r` reads
//! with `getenv` (no lock: a concurrent `setenv` frees the array it
//! walks). Every C time call here holds [`ZONE`] shared, and
//! [`reload_zone`] changes `TZ` and the zone while holding it alone, so
//! the logging threads (each log line is stamped with the local time)
//! never read the environment while it changes.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::sync::{OnceLock, PoisonError, RwLock, RwLockReadGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// Held shared around the C library's time calls, alone by
/// [`reload_zone`] (see the module documentation). Never taken twice by
/// one thread.
static ZONE: RwLock<()> = RwLock::new(());

fn zone_shared() -> RwLockReadGuard<'static, ()> {
    ZONE.read().unwrap_or_else(PoisonError::into_inner)
}

unsafe extern "C" {
    /// `tzset(3)`, in both glibc and musl.
    fn tzset();
}

/// `tzset(3)`, [`ZONE`] already held (shared, or alone by
/// [`reload_zone`]): no `TZ` change runs meanwhile.
fn tzset_locked() {
    // SAFETY: a libc call without arguments; `TZ`, which it reads, changes
    // only with `ZONE` held alone (see the module documentation).
    unsafe { tzset() };
}

/// Makes the C library read its time zone again, `TZ` set to `tz` first
/// when given: what a time zone change calls, with no time conversion in
/// progress on any thread (see the module documentation).
pub fn reload_zone(tz: Option<&str>) {
    let _zone = ZONE.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(tz) = tz {
        // SAFETY: the other threads' reads of the environment that run
        // concurrently with Rust code are the C library's time calls,
        // which wait for `ZONE`; Rust's own readers take std's lock.
        unsafe { std::env::set_var("TZ", tz) };
    }
    tzset_locked();
}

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
        let mut tm = zeroed_tm();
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

/// An all-zero `struct tm` (no zone name).
fn zeroed_tm() -> libc::tm {
    libc::tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    }
}

/// C `mktime`: normalizes `tm` in place and returns the time (`-1` on
/// error).
fn mktime(tm: &mut Tm) -> TimeT {
    let mut c = tm.to_libc();
    let _zone = zone_shared();
    let time = mktime_locked(&mut c);
    *tm = Tm::from_libc(&c);
    time as TimeT
}

/// C `mktime` of a C `struct tm`, [`ZONE`] already held.
#[allow(deprecated)]
fn mktime_locked(tm: &mut libc::tm) -> libc::time_t {
    // SAFETY: `tm` is a valid, exclusively borrowed `struct tm`; the zone
    // does not change meanwhile (`ZONE`).
    unsafe { libc::mktime(tm) }
}

/// C `localtime` (reentrant variant). ES bug fixed: ES dereferences the
/// result without a check (null for an unrepresentable time: crash); a
/// zeroed struct here.
// `libc::time_t` is flagged deprecated on 32-bit musl (it is 32-bit there;
// musl keeps the 32-bit `localtime_r`/`mktime` symbols for that ABI).
#[allow(deprecated)]
fn localtime(time: TimeT) -> libc::tm {
    let _zone = zone_shared();
    localtime_unlocked(time)
}

/// [`localtime`], [`ZONE`] already held.
#[allow(deprecated)]
fn localtime_unlocked(time: TimeT) -> libc::tm {
    let t = time as libc::time_t;
    let mut tm = zeroed_tm();
    // SAFETY: both pointers are valid for the call.
    unsafe { libc::localtime_r(&raw const t, &raw mut tm) };
    tm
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
    // `time(NULL)`: the whole seconds of the real-time clock
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as TimeT,
        Err(e) => -(e.duration().as_secs() as TimeT) - TimeT::from(e.duration().subsec_nanos() > 0),
    }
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
///
/// The formatting is glibc's `strftime` in the "C" locale (see
/// [`strftime`]), not the target's: musl's differs (years above 9999 get a
/// `+`, small years are zero-padded to 4 digits, unknown conversions fail),
/// and ES is built against glibc.
pub fn time_to_string(time: TimeT, format: &str) -> String {
    // held until the zone name (`%Z`, a pointer into the zone data) is read
    let _zone = zone_shared();
    let time_struct = localtime_unlocked(time);
    // `c_str()`: the format ends at its first NUL
    let format = format.split('\0').next().unwrap_or("");

    // Use strftime to format the string
    match strftime_unlocked(format.as_bytes(), &time_struct, 256) {
        Some(out) => String::from_utf8_lossy(&out).into_owned(),
        None => String::new(),
    }
}

/// A locale's `LC_TIME` date format (glibc's `d_fmt`, what `%x` prints)
/// and, when that format names them, its abbreviated day and month names.
#[derive(Debug, PartialEq)]
pub struct LocaleDate {
    pub name: &'static str,
    pub d_fmt: &'static str,
    pub abday: Option<[&'static str; 7]>,
    pub abmon: Option<[&'static str; 12]>,
}

const fn date(name: &'static str, d_fmt: &'static str) -> LocaleDate {
    LocaleDate {
        name,
        d_fmt,
        abday: None,
        abmon: None,
    }
}

const NORWEGIAN_ABMON: [&str; 12] = [
    "jan.", "feb.", "mars", "april", "mai", "juni", "juli", "aug.", "sep.", "okt.", "nov.", "des.",
];

/// glibc's (2.43) `d_fmt` of the languages of Batocera's SYSTEM LANGUAGE
/// menu (`system.language`, which Batocera's launcher exports as `LANG`),
/// sorted by name.
static LOCALE_DATES: [LocaleDate; 36] = [
    LocaleDate {
        abmon: Some([
            "ينا", "فبر", "مار", "أبر", "ماي", "يون", "يول", "أغس", "سبت", "أكت", "نوف", "ديس",
        ]),
        ..date("ar_YE", "%d %b, %Y")
    },
    date("ca_ES", "%-d/%-m/%y"),
    date("cs_CZ", "%-d.%-m.%Y"),
    date("cy_GB", "%d.%m.%y"),
    date("de_DE", "%d.%m.%Y"),
    date("el_GR", "%d/%m/%Y"),
    date("en_GB", "%d/%m/%y"),
    date("en_US", "%m/%d/%Y"),
    date("es_ES", "%d/%m/%y"),
    date("es_MX", "%d/%m/%y"),
    LocaleDate {
        abday: Some(["ig.", "al.", "ar.", "az.", "og.", "or.", "lr."]),
        abmon: Some([
            "urt", "ots", "mar", "api", "mai", "eka", "uzt", "abu", "ira", "urr", "aza", "abe",
        ]),
        ..date("eu_ES", "%a, %Y.eko %bren %da")
    },
    date("fi_FI", "%d.%m.%Y"),
    date("fr_FR", "%d/%m/%Y"),
    date("gl_ES", "%d/%m/%y"),
    date("he_IL", "%d/%m/%y"),
    date("hu_HU", "%Y-%m-%d"),
    date("id_ID", "%d/%m/%y"),
    date("it_IT", "%d/%m/%Y"),
    date("ja_JP", "%Y年%m月%d日"),
    date("ko_KR", "%Y년 %m월 %d일"),
    LocaleDate {
        abmon: Some(NORWEGIAN_ABMON),
        ..date("nb_NO", "%d. %b %Y")
    },
    date("nl_NL", "%d-%m-%y"),
    LocaleDate {
        abmon: Some(NORWEGIAN_ABMON),
        ..date("nn_NO", "%d. %b %Y")
    },
    date("oc_FR", "%d/%m/%Y"),
    date("pl_PL", "%d.%m.%Y"),
    date("pt_BR", "%d/%m/%Y"),
    date("pt_PT", "%d/%m/%Y"),
    date("ro_RO", "%d.%m.%Y"),
    date("ru_RU", "%d.%m.%Y"),
    date("sk_SK", "%d.%m.%Y"),
    date("sv_SE", "%Y-%m-%d"),
    date("tr_TR", "%d-%m-%Y"),
    date("uk_UA", "%d.%m.%y"),
    date("vi_VN", "%d/%m/%Y"),
    date("zh_CN", "%Y年%m月%d日"),
    date("zh_TW", "%Y年%m月%d日"),
];

/// The locale `setlocale(LC_TIME, "")` selects from a value of `LC_ALL`,
/// `LC_TIME` or `LANG` (`fr_FR.UTF-8`, `fr_FR@euro`...): its language and
/// territory, `None` when it is not one of [`LOCALE_DATES`] (the "C"
/// locale, as glibc falls back to when the locale is not installed).
pub fn locale_date(value: &str) -> Option<&'static LocaleDate> {
    let name = value.split(['.', '@']).next().unwrap_or("");
    LOCALE_DATES
        .binary_search_by(|l| l.name.cmp(name))
        .ok()
        .map(|i| &LOCALE_DATES[i])
}

/// [`locale_date`] of the environment, read once: the first of `LC_ALL`,
/// `LC_TIME` and `LANG` that is set and not empty.
fn environment_locale_date() -> Option<&'static LocaleDate> {
    static LOCALE: OnceLock<Option<&'static LocaleDate>> = OnceLock::new();
    *LOCALE.get_or_init(|| {
        ["LC_ALL", "LC_TIME", "LANG"]
            .into_iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .and_then(|v| locale_date(&v))
    })
}

/// Batocera's `setlocale(LC_TIME, "")` (at start-up) then `strftime` of
/// a format with `%x` (the `lastPlayedDate` system property,
/// `DateTime::toLocalTimeString`): the date in the format of the
/// environment's locale, the "C" locale's (`%m/%d/%y`) without one. Only
/// `%x` is localized (Batocera's callers use no other name or format of
/// the locale); ES's own dates stay in the "C" locale ([`time_to_string`]).
pub fn time_to_locale_string(time: TimeT, format: &str) -> String {
    time_to_string_in(time, format, environment_locale_date())
}

/// [`time_to_locale_string`] in `locale` ("C" for `None`).
pub fn time_to_string_in(time: TimeT, format: &str, locale: Option<&LocaleDate>) -> String {
    let Some(locale) = locale else {
        return time_to_string(time, format);
    };
    let _zone = zone_shared();
    let tm = localtime_unlocked(time);
    // the locale's names written into its date format
    let mut d_fmt = String::with_capacity(locale.d_fmt.len() + 8);
    let mut rest = locale.d_fmt;
    while let Some(i) = rest.find('%') {
        d_fmt.push_str(&rest[..i]);
        let conv = rest[i + 1..].chars().next();
        let name = match conv {
            Some('a') => locale.abday.map(|t| name_of(&t, tm.tm_wday)),
            Some('b') => locale.abmon.map(|t| name_of(&t, tm.tm_mon)),
            _ => None,
        };
        match (name, conv) {
            (Some(name), _) => d_fmt.push_str(name),
            (None, Some(c)) => {
                d_fmt.push('%');
                d_fmt.push(c);
            }
            (None, None) => d_fmt.push('%'),
        }
        rest = &rest[i + 1 + conv.map_or(0, char::len_utf8)..];
    }
    d_fmt.push_str(rest);

    // `%x` replaced by the locale's format (`%%` kept as is)
    let format = format.split('\0').next().unwrap_or("");
    let mut expanded = String::with_capacity(format.len() + d_fmt.len());
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            expanded.push(c);
            continue;
        }
        match chars.next() {
            Some('x') => expanded.push_str(&d_fmt),
            Some(next) => {
                expanded.push('%');
                expanded.push(next);
            }
            None => expanded.push('%'),
        }
    }
    match strftime_unlocked(expanded.as_bytes(), &tm, 256) {
        Some(out) => String::from_utf8_lossy(&out).into_owned(),
        None => String::new(),
    }
}

/// The "C" locale's names (`LC_TIME`).
const ABDAY: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const DAY: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const ABMON: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MON: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A name of the table, `"?"` when the index is out of range.
fn name_of(table: &[&'static str], index: i32) -> &'static str {
    usize::try_from(index)
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or("?")
}

/// The days of the ISO week of `yday` (with weekday `wday`) before the
/// Monday starting it, relative to week 1 (the week with the year's first
/// Thursday): negative when `yday` is in the last week of the previous
/// year.
fn iso_week_days(yday: i32, wday: i32) -> i32 {
    const MONDAY: i32 = 1;
    const THURSDAY: i32 = 4;
    // a multiple of 7 making the left operand of % non-negative for any
    // day of the year from -366
    const BIG_ENOUGH_MULTIPLE_OF_7: i32 = (366 / 7 + 2) * 7;
    yday - (yday - wday + THURSDAY + BIG_ENOUGH_MULTIPLE_OF_7) % 7 + THURSDAY - MONDAY
}

fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// The zone name glibc's `%Z` prints: `tm_zone`, else `tzname[tm_isdst]`.
fn zone_name(tm: &libc::tm) -> Vec<u8> {
    let zone = if tm.tm_zone.is_null() {
        Vec::new()
    } else {
        // SAFETY: `tm_zone` points to a NUL-terminated string owned by the
        // C library (set by `localtime_r`).
        unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }
            .to_bytes()
            .to_vec()
    };
    if !zone.is_empty() || tm.tm_isdst < 0 {
        return zone;
    }
    if tm.tm_isdst > 1 {
        return b"?".to_vec();
    }
    unsafe extern "C" {
        static tzname: [*const libc::c_char; 2];
    }
    // it initializes `tzname`
    tzset_locked();
    // SAFETY: `tzname` is two pointers, written by `tzset` above.
    let name = unsafe { tzname[tm.tm_isdst as usize] };
    if name.is_null() {
        Vec::new()
    } else {
        // SAFETY: `tzname`'s entries are NUL-terminated strings.
        unsafe { std::ffi::CStr::from_ptr(name) }
            .to_bytes()
            .to_vec()
    }
}

/// The conversion being output: flags, width and case of one `%` spec.
struct Spec {
    /// `_`, `-`, `0` or 0.
    pad: u8,
    /// -1 when not given.
    width: i32,
    upcase: bool,
    lowcase: bool,
}

/// The output of [`strftime`]: fails (`None`) as soon as the result does
/// not fit in `max - 1` bytes.
struct Out {
    buf: Vec<u8>,
    max: usize,
}

impl Out {
    /// Appends `n` bytes produced by `f`, right-aligned in the spec's width
    /// (zeros with the `0` flag, else spaces).
    fn add(&mut self, spec: &Spec, n: usize, f: impl FnOnce(&mut Vec<u8>)) -> Option<()> {
        let delta = usize::try_from(spec.width).unwrap_or(0).saturating_sub(n);
        let incr = n.saturating_add(delta);
        if incr >= self.max.saturating_sub(self.buf.len()) {
            return None;
        }
        let fill = if spec.pad == b'0' { b'0' } else { b' ' };
        self.buf.extend(std::iter::repeat_n(fill, delta));
        f(&mut self.buf);
        Some(())
    }

    /// Appends `s` like [`add`](Self::add), case converted.
    fn cpy(&mut self, spec: &Spec, s: &[u8]) -> Option<()> {
        self.add(spec, s.len(), |buf| {
            buf.extend(s.iter().map(|&c| {
                if spec.lowcase {
                    c.to_ascii_lowercase()
                } else if spec.upcase {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            }));
        })
    }

    /// A number with at least `digits` characters (sign included): spaces
    /// before it with the `_` flag, zeros after the sign otherwise, none
    /// with `-`; then the remaining width.
    fn number(&mut self, spec: &mut Spec, digits: i32, value: i64) -> Option<()> {
        let mut text = Vec::with_capacity(21);
        if value < 0 {
            text.push(b'-');
        }
        text.extend_from_slice(value.unsigned_abs().to_string().as_bytes());

        if spec.pad != b'-' {
            let padding = i64::from(digits) - text.len() as i64;
            if padding > 0 {
                let padding = padding as usize;
                if spec.pad == b'_' {
                    if padding >= self.max.saturating_sub(self.buf.len()) {
                        return None;
                    }
                    self.buf.extend(std::iter::repeat_n(b' ', padding));
                    spec.width = if spec.width > padding as i32 {
                        spec.width - padding as i32
                    } else {
                        0
                    };
                } else {
                    if digits as usize >= self.max.saturating_sub(self.buf.len()) {
                        return None;
                    }
                    let digits_at = usize::from(value < 0);
                    text.splice(digits_at..digits_at, std::iter::repeat_n(b'0', padding));
                    spec.width = 0;
                }
            }
        }

        self.cpy(spec, &text)
    }
}

/// glibc's `strftime` (2.x, "C" locale): every conversion, the GNU flags
/// (`_` `-` `0` `^` `#`), field widths and the `E` / `O` modifiers, with
/// glibc's results where implementations differ: numbers are printed with
/// their own number of digits unless a width asks for more (`%Y` of year 5
/// is `5`, of year 172340101 `172340101`), `%C` and `%y` follow the
/// floor-division rules for negative years, an unknown or invalid
/// conversion is copied as is (`%v`, `%OY`), and a `%` ending the format is
/// printed. `None` when the result needs `max` bytes or more (`strftime`
/// returning 0).
///
/// Written from glibc's documented behavior and checked against it (unit
/// tests on glibc targets, `tests/es_reference_utils.rs`); no C library
/// formatting is used, so every target prints the same as ES on glibc.
#[cfg(test)]
fn strftime(format: &[u8], tm: &libc::tm, max: usize) -> Option<Vec<u8>> {
    let _zone = zone_shared();
    strftime_unlocked(format, tm, max)
}

/// [`strftime`], [`ZONE`] already held (`%s` and `%Z` call the C library).
fn strftime_unlocked(format: &[u8], tm: &libc::tm, max: usize) -> Option<Vec<u8>> {
    let mut out = Out {
        buf: Vec::with_capacity(format.len() + 16),
        max,
    };
    strftime_into(&mut out, format, tm)?;
    Some(out.buf)
}

fn strftime_into(out: &mut Out, format: &[u8], tm: &libc::tm) -> Option<()> {
    let hour12 = match tm.tm_hour {
        h if h > 12 => h - 12,
        0 => 12,
        h => h,
    };
    let at = |i: usize| format.get(i).copied().unwrap_or(0);

    let mut f = 0;
    while f < format.len() {
        let mut spec = Spec {
            pad: 0,
            width: -1,
            upcase: false,
            lowcase: false,
        };
        let mut change_case = false;

        if format[f] != b'%' {
            out.add(&spec, 1, |buf| buf.push(format[f]))?;
            f += 1;
            continue;
        }
        let start = f;

        // flags
        loop {
            f += 1;
            match at(f) {
                c @ (b'_' | b'-' | b'0') => spec.pad = c,
                b'^' => spec.upcase = true,
                b'#' => change_case = true,
                _ => break,
            }
        }

        // field width (GNU extension), saturating at INT_MAX
        if at(f).is_ascii_digit() {
            let mut width: i32 = 0;
            while at(f).is_ascii_digit() {
                let digit = i32::from(at(f) - b'0');
                width = width
                    .checked_mul(10)
                    .and_then(|w| w.checked_add(digit))
                    .unwrap_or(i32::MAX);
                f += 1;
            }
            spec.width = width;
        }

        // modifiers
        let modifier = match at(f) {
            c @ (b'E' | b'O') => {
                f += 1;
                c
            }
            _ => 0,
        };

        let year = tm.tm_year.wrapping_add(1900);
        let width_or = |d: i32, spec: &Spec| d.max(spec.width);
        let mut subformat: Option<&[u8]> = None;
        let mut bad = false;

        match at(f) {
            b'%' if modifier == 0 => out.add(&spec, 1, |buf| buf.push(b'%'))?,
            b'a' | b'A' if modifier == 0 => {
                if change_case {
                    spec.upcase = true;
                    spec.lowcase = false;
                }
                let table: &[&str] = if at(f) == b'a' { &ABDAY } else { &DAY };
                out.cpy(&spec, name_of(table, tm.tm_wday).as_bytes())?;
            }
            b'b' | b'h' | b'B' if modifier != b'E' => {
                if change_case {
                    spec.upcase = true;
                    spec.lowcase = false;
                }
                // the "C" locale's alternative month names (`O`) are the
                // same
                let table: &[&str] = if at(f) == b'B' { &MON } else { &ABMON };
                out.cpy(&spec, name_of(table, tm.tm_mon).as_bytes())?;
            }
            b'c' if modifier != b'O' => subformat = Some(b"%a %b %e %H:%M:%S %Y"),
            b'C' => {
                let digits = width_or(1, &spec);
                out.number(
                    &mut spec,
                    digits,
                    i64::from(year / 100 - i32::from(year % 100 < 0)),
                )?;
            }
            b'x' if modifier != b'O' => subformat = Some(b"%m/%d/%y"),
            b'D' if modifier == 0 => subformat = Some(b"%m/%d/%y"),
            b'd' if modifier != b'E' => {
                let digits = width_or(2, &spec);
                out.number(&mut spec, digits, i64::from(tm.tm_mday))?;
            }
            b'e' | b'k' | b'l' if modifier != b'E' => {
                // space padded unless overwritten by the `0` or `-` flag
                if spec.pad != b'0' && spec.pad != b'-' {
                    spec.pad = b'_';
                }
                let value = match at(f) {
                    b'e' => tm.tm_mday,
                    b'k' => tm.tm_hour,
                    _ => hour12,
                };
                let digits = width_or(2, &spec);
                out.number(&mut spec, digits, i64::from(value))?;
            }
            b'F' if modifier == 0 => subformat = Some(b"%Y-%m-%d"),
            c @ (b'H' | b'I' | b'j' | b'M' | b'm' | b'S' | b'U' | b'W' | b'w')
                if modifier != b'E' =>
            {
                let (d, value) = match c {
                    b'H' => (2, tm.tm_hour),
                    b'I' => (2, hour12),
                    b'j' => (3, tm.tm_yday.wrapping_add(1)),
                    b'M' => (2, tm.tm_min),
                    b'm' => (2, tm.tm_mon.wrapping_add(1)),
                    b'S' => (2, tm.tm_sec),
                    b'U' => (2, (tm.tm_yday - tm.tm_wday + 7) / 7),
                    b'W' => (2, (tm.tm_yday - (tm.tm_wday - 1 + 7) % 7 + 7) / 7),
                    _ => (1, tm.tm_wday),
                };
                let digits = width_or(d, &spec);
                out.number(&mut spec, digits, i64::from(value))?;
            }
            b'n' => out.add(&spec, 1, |buf| buf.push(b'\n'))?,
            b't' => out.add(&spec, 1, |buf| buf.push(b'\t'))?,
            c @ (b'P' | b'p') => {
                if c == b'P' {
                    spec.lowcase = true;
                }
                if change_case {
                    spec.upcase = false;
                    spec.lowcase = true;
                }
                out.cpy(&spec, if tm.tm_hour > 11 { b"PM" } else { b"AM" })?;
            }
            b'R' => subformat = Some(b"%H:%M"),
            b'r' => subformat = Some(b"%I:%M:%S %p"),
            b'X' if modifier != b'O' => subformat = Some(b"%H:%M:%S"),
            b'T' => subformat = Some(b"%H:%M:%S"),
            b's' => {
                let mut copy = *tm;
                #[allow(clippy::unnecessary_cast)]
                let t = mktime_locked(&mut copy) as i64;
                // digits = 1: only the width pads
                out.number(&mut spec, 1, t)?;
            }
            b'u' => {
                let digits = width_or(1, &spec);
                out.number(&mut spec, digits, i64::from((tm.tm_wday - 1 + 7) % 7 + 1))?;
            }
            c @ (b'V' | b'g' | b'G') if modifier != b'E' => {
                let mut year = year;
                let mut days = iso_week_days(tm.tm_yday, tm.tm_wday);
                if days < 0 {
                    // This ISO week belongs to the previous year.
                    year = year.wrapping_sub(1);
                    days = iso_week_days(tm.tm_yday + (365 + i32::from(is_leap(year))), tm.tm_wday);
                } else {
                    let d =
                        iso_week_days(tm.tm_yday - (365 + i32::from(is_leap(year))), tm.tm_wday);
                    if d >= 0 {
                        // This ISO week belongs to the next year.
                        year = year.wrapping_add(1);
                        days = d;
                    }
                }
                let (d, value) = match c {
                    b'g' => (2, (year % 100 + 100) % 100),
                    b'G' => (1, year),
                    _ => (2, days / 7 + 1),
                };
                let digits = width_or(d, &spec);
                out.number(&mut spec, digits, i64::from(value))?;
            }
            b'Y' if modifier != b'O' => {
                let digits = width_or(1, &spec);
                out.number(&mut spec, digits, i64::from(year))?;
            }
            b'y' => {
                let digits = width_or(2, &spec);
                out.number(&mut spec, digits, i64::from((tm.tm_year % 100 + 100) % 100))?;
            }
            b'Z' => {
                if change_case {
                    spec.upcase = false;
                    spec.lowcase = true;
                }
                out.cpy(&spec, &zone_name(tm))?;
            }
            b'z' => {
                if tm.tm_isdst >= 0 {
                    // `c_long` is `i32` on 32-bit targets
                    #[allow(clippy::unnecessary_cast)]
                    let mut diff = tm.tm_gmtoff as i32;
                    if diff < 0 {
                        out.add(&spec, 1, |buf| buf.push(b'-'))?;
                        diff = diff.wrapping_neg();
                    } else {
                        out.add(&spec, 1, |buf| buf.push(b'+'))?;
                    }
                    diff /= 60;
                    let digits = width_or(4, &spec);
                    out.number(&mut spec, digits, i64::from((diff / 60) * 100 + diff % 60))?;
                }
            }
            _ => bad = true,
        }

        if let Some(subfmt) = subformat {
            // the sub-format's own output, padded to the width as a whole
            let mut sub = Out {
                buf: Vec::with_capacity(32),
                max: usize::MAX,
            };
            strftime_into(&mut sub, subfmt, tm)?;
            let from = out.buf.len();
            out.add(&spec, sub.buf.len(), |buf| buf.extend_from_slice(&sub.buf))?;
            if spec.upcase {
                out.buf[from..].make_ascii_uppercase();
            }
        }

        if bad {
            // Unknown format; output the format from its last '%' (a `%`
            // ending the format is printed alone)
            let end = if f >= format.len() { f - 1 } else { f };
            let from = (start..=end)
                .rev()
                .find(|&i| format[i] == b'%')
                .unwrap_or(start);
            out.cpy(&spec, &format[from..=end])?;
            f = end;
        }

        f += 1;
    }

    Some(())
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

/// Batocera's `secondsToString(seconds)` for a play time (more than 0
/// seconds): days, hours and minutes, or hours and minutes, or minutes,
/// or seconds (`3 d 2 h 5 mn`, `30 h`, `12 sec`). `tr` translates the
/// `%d d`, `%d h`, `%d mn` and `%d sec` units.
pub fn seconds_to_string(seconds: i64, tr: impl Fn(&str) -> String) -> String {
    let d = seconds / 86400;
    let h = (seconds / 3600) % 24;
    let m = (seconds / 60) % 60;
    let s = seconds % 60;
    let unit = |key: &str, n: i64| tr(key).replacen("%d", &n.to_string(), 1);
    let mut text = if d > 1 {
        let mut text = unit("%d d", d);
        if h > 0 {
            text = format!("{text} {}", unit("%d h", h));
        }
        text
    } else if h > 0 || d > 0 {
        unit("%d h", h + d * 24)
    } else if m > 0 {
        return unit("%d mn", m);
    } else {
        return unit("%d sec", s);
    };
    if m > 0 {
        text = format!("{text} {}", unit("%d mn", m));
    }
    text
}

/// Batocera's `secondsToString(seconds, true)`: `[DD<day_separator>]HH:MM:SS`
/// or `MM:SS`.
pub fn seconds_to_clock(seconds: i64, day_separator: char) -> String {
    let d = seconds / 86400;
    let h = (seconds / 3600) % 24;
    let m = (seconds / 60) % 60;
    let s = seconds % 60;
    if d > 0 {
        format!("{d:02}{day_separator}{h:02}:{m:02}:{s:02}")
    } else if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batocera's `%x` after `setlocale(LC_TIME, "")`: glibc's results
    /// (`LC_ALL=<locale>.UTF-8 date +%x`); the cabinet showed `11/11/26`
    /// where Batocera shows `11/11/2026` in French.
    #[test]
    fn locale_dates() {
        assert!(LOCALE_DATES.windows(2).all(|w| w[0].name < w[1].name));
        let t = string_to_time("20261111T120000", DEFAULT_FORMAT);
        let x = |locale: &str| time_to_string_in(t, "%x", locale_date(locale));
        assert_eq!(x("fr_FR.UTF-8"), "11/11/2026");
        assert_eq!(x("fr_FR@euro"), "11/11/2026");
        assert_eq!(x("en_US.UTF-8"), "11/11/2026");
        assert_eq!(x("en_GB.UTF-8"), "11/11/26");
        assert_eq!(x("de_DE.UTF-8"), "11.11.2026");
        assert_eq!(x("ja_JP.UTF-8"), "2026年11月11日");
        assert_eq!(x("nb_NO.UTF-8"), "11. nov. 2026");
        assert_eq!(x("eu_ES.UTF-8"), "az., 2026.eko azaren 11a");
        assert_eq!(x("ar_YE.UTF-8"), "11 نوف, 2026");
        // the "C" locale: unknown, language alone, "C" / "POSIX"
        for c in ["", "C", "POSIX", "C.UTF-8", "fr", "xx_XX.UTF-8"] {
            assert_eq!(locale_date(c), None, "{c}");
            assert_eq!(x(c), "11/11/26");
        }
        let may = string_to_time("20260528T093000", DEFAULT_FORMAT);
        let ca = locale_date("ca_ES.UTF-8");
        assert_eq!(time_to_string_in(may, "%x", ca), "28/5/26");
        // `toLocalTimeString`; `%%x` is not the date
        assert_eq!(
            time_to_string_in(t, "%x %R|%%x", locale_date("fr_FR.UTF-8")),
            "11/11/2026 12:00|%x"
        );
    }

    #[test]
    fn play_times() {
        let same = |k: &str| k.to_owned();
        assert_eq!(seconds_to_string(12, same), "12 sec");
        assert_eq!(seconds_to_string(125, same), "2 mn");
        assert_eq!(seconds_to_string(3600, same), "1 h");
        assert_eq!(seconds_to_string(3660, same), "1 h 1 mn");
        assert_eq!(seconds_to_string(86400 + 60, same), "24 h 1 mn");
        assert_eq!(seconds_to_string(2 * 86400, same), "2 d");
        assert_eq!(
            seconds_to_string(2 * 86400 + 3600 + 60, same),
            "2 d 1 h 1 mn"
        );
        assert_eq!(seconds_to_string(3 * 86400 + 60, same), "3 d 1 mn");
        assert_eq!(seconds_to_string(65, |k| k.replace("mn", "min")), "1 min");
        assert_eq!(seconds_to_clock(65, ' '), "01:05");
        assert_eq!(seconds_to_clock(3665, ' '), "01:01:05");
        assert_eq!(seconds_to_clock(86400 + 5, ' '), "01 00:00:05");
        assert_eq!(seconds_to_clock(86400 + 5, ':'), "01:00:00:05");
    }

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

    fn tm_of(year: i64, mon: i32, mday: i32, hour: i32, wday: i32, yday: i32) -> libc::tm {
        let mut tm = zeroed_tm();
        tm.tm_year = (year - 1900) as i32;
        tm.tm_mon = mon;
        tm.tm_mday = mday;
        tm.tm_hour = hour;
        tm.tm_min = 7;
        tm.tm_sec = 9;
        tm.tm_wday = wday;
        tm.tm_yday = yday;
        tm.tm_isdst = i32::from(hour == 12) - i32::from(hour == 23);
        tm
    }

    fn ours(format: &str, tm: &libc::tm) -> String {
        strftime(format.as_bytes(), tm, 256)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    }

    #[test]
    fn strftime_is_glibc() {
        // what glibc prints, on every target (musl differs)
        let tm = tm_of(5, 1, 3, 0, 2, 33);
        assert_eq!(ours("%Y|%C|%y|%G|%g|%F", &tm), "5|0|05|5|05|5-02-03");
        let tm = tm_of(172_340_101, 1, 3, 13, 2, 33);
        assert_eq!(ours("%Y%m%dT%H%M%S", &tm), "1723401010203T130709");
        assert_eq!(
            ours("%C %y %10Y %_12Y|%-Y", &tm),
            "1723401 01 0172340101    172340101|172340101"
        );
        let tm = tm_of(-1901, 1, 3, 0, 2, 33);
        assert_eq!(ours("%Y %C %y %08Y", &tm), "-1901 -20 99 -0001901");
        let tm = tm_of(1994, 2, 7, 15, 1, 65);
        assert_eq!(
            ours("%a %A %b %B %h %^a %#B %p %P %#p %I %l %k %e|%-e|%0e", &tm),
            "Mon Monday Mar March Mar MON MARCH PM pm pm 03  3 15  7|7|07"
        );
        assert_eq!(
            ours("%c|%x|%X|%D|%r|%R|%T|%^c", &tm),
            "Mon Mar  7 15:07:09 1994|03/07/94|15:07:09|03/07/94|03:07:09 PM|15:07|15:07:09|\
             MON MAR  7 15:07:09 1994"
        );
        assert_eq!(
            ours("%j %U %W %V %u %w %n%t%%", &tm),
            "066 10 10 10 1 1 \n\t%"
        );
        // unknown and invalid conversions are copied from their last %, in
        // the field width; a final % is printed
        assert_eq!(ours("%v %OY %Ed %E%% %5", &tm), "%v %OY %Ed %%    %5");
        assert_eq!(ours("x%", &tm), "x%");
        // the 256 byte buffer
        assert_eq!(ours(&"x".repeat(255), &tm).len(), 255);
        assert_eq!(ours(&"x".repeat(256), &tm), "");
        assert_eq!(ours("%300Y", &tm), "");
        assert_eq!(ours("%2147483648Y", &tm), "");
    }

    /// A zone change waits for the time conversions in progress (the
    /// logging threads read `TZ` inside `localtime_r`).
    #[test]
    fn zone_changes_wait_for_conversions() {
        // tzset changes the C library's zone under the strftime tests
        let _lock = crate::core::test_lock::lock();
        let before = std::env::var_os("TZ");
        let reader = zone_shared();
        let writer = std::thread::spawn(|| reload_zone(None));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!writer.is_finished());
        drop(reader);
        writer.join().unwrap();
        // a conversion after it works, and `TZ` was left alone
        assert!(!time_to_string(0, "%Y").is_empty());
        assert_eq!(std::env::var_os("TZ"), before);
    }

    /// Our strftime against the C library's, where that is glibc.
    #[cfg(target_env = "gnu")]
    #[test]
    fn strftime_matches_the_c_library() {
        // a concurrent tzset (time zone tests) would change %Z/%z
        let _lock = crate::core::test_lock::lock();
        fn theirs(format: &str, tm: &libc::tm) -> String {
            let c = std::ffi::CString::new(format).unwrap();
            let mut buf = [0u8; 256];
            // SAFETY: valid buffer, format and tm.
            let len = unsafe { libc::strftime(buf.as_mut_ptr().cast(), buf.len(), c.as_ptr(), tm) };
            String::from_utf8_lossy(&buf[..len]).into_owned()
        }

        let mut tms = Vec::new();
        for year in [
            -2_147_481_748,
            -100_000,
            -1901,
            -1900,
            -101,
            -100,
            -99,
            -5,
            -1,
            0,
            1,
            5,
            99,
            100,
            999,
            1000,
            1899,
            1900,
            1970,
            1994,
            2000,
            2038,
            9999,
            10000,
            12345,
            99999,
            172_340_101,
            2_147_483_647,
        ] {
            for (mon, mday, yday, wday) in [
                (0, 1, 0, 0),
                (0, 1, 0, 4),
                (0, 3, 2, 6),
                (11, 31, 364, 1),
                (11, 29, 363, 3),
                (5, 15, 165, 5),
                (13, 40, 400, 9),
                (-1, 0, -1, -1),
            ] {
                for hour in [0, 11, 12, 23] {
                    tms.push(tm_of(year, mon, mday, hour, wday, yday));
                }
            }
        }
        for t in (-4_000_000_000i64..4_000_000_000).step_by(37_000_017) {
            tms.push(localtime(t));
        }

        let convs = "aAbBcCdDeFgGhHIjklmMnpPrRsStTuUVwWxXyYzZ%vEOqJ";
        let mut formats: Vec<String> = Vec::new();
        for c in convs.chars() {
            for prefix in [
                "", "_", "-", "0", "^", "#", "^#", "_5", "-5", "05", "5", "12", "E", "O", "_E",
                "3O", "0_",
            ] {
                formats.push(format!("%{prefix}{c}"));
            }
        }
        formats.extend(
            [
                "",
                "%",
                "x%",
                "%E",
                "%O",
                "%5",
                "%_",
                "%E%",
                "%%%",
                "a%Yb%%c",
                "%Y%m%dT%H%M%S",
                "%b %d %T ",
                "%m/%d/%Y",
                "%Y-%m-%d",
            ]
            .iter()
            .map(|s| (*s).to_owned()),
        );

        // glibc's localtime_r sets tzname to the zone of the time it
        // converts: another test's log line between ours and theirs would
        // change the %Z of these tms (no tm_zone). The zone lock keeps
        // the logging threads out.
        let _zone = ZONE.write().unwrap_or_else(PoisonError::into_inner);
        let ours = |format: &str, tm: &libc::tm| {
            strftime_unlocked(format.as_bytes(), tm, 256)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        };
        let mut checked = 0;
        for tm in &tms {
            for f in &formats {
                assert_eq!(
                    ours(f, tm),
                    theirs(f, tm),
                    "format {f:?} year {}",
                    i64::from(tm.tm_year) + 1900
                );
                checked += 1;
            }
        }
        assert!(checked > 100_000);
    }
}
