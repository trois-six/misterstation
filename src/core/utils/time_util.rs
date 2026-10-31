//! Port of `es-core/src/utils/TimeUtil.{h,cpp}` (`Utils::Time`).
//! TODO: bodies not ported yet; signatures are the contract.

/// `time_t`.
pub type TimeT = i64;

pub const NOT_A_DATE_TIME: TimeT = 0;

/// `BLANK_DATE`: 1970-01-02 00:00 local time.
pub fn blank_date() -> TimeT {
    todo!()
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

/// `Utils::Time::DateTime`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateTime {
    time: TimeT,
    time_struct: Tm,
    iso_string: String,
}

impl DateTime {
    pub fn new() -> Self {
        todo!()
    }
    pub fn from_time(_time: TimeT) -> Self {
        todo!()
    }
    pub fn from_tm(_tm: &Tm) -> Self {
        todo!()
    }
    pub fn from_iso_string(_iso: &str) -> Self {
        todo!()
    }
    pub fn set_time(&mut self, _time: TimeT) {
        todo!()
    }
    pub fn get_time(&self) -> TimeT {
        self.time
    }
    pub fn set_time_struct(&mut self, _tm: &Tm) {
        todo!()
    }
    pub fn get_time_struct(&self) -> &Tm {
        &self.time_struct
    }
    pub fn set_iso_string(&mut self, _iso: &str) {
        todo!()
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
    pub fn new(_time: TimeT) -> Self {
        todo!()
    }
}

pub fn now() -> TimeT {
    todo!()
}
/// `stringToTime(string, format = "%Y%m%dT%H%M%S")`.
pub fn string_to_time(_string: &str, _format: &str) -> TimeT {
    todo!()
}
/// `timeToString(time, format = "%Y%m%dT%H%M%S")`.
pub fn time_to_string(_time: TimeT, _format: &str) -> String {
    todo!()
}
pub fn days_in_month(_year: i32, _month: i32) -> i32 {
    todo!()
}
pub fn days_in_year(_year: i32) -> i32 {
    todo!()
}
