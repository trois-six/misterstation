//! The real-time clock's requests (`linux/rtc.h`).

use std::io;
use std::os::fd::AsFd;

use bytemuck::{Pod, Zeroable};

use super::ioctl::{self, ior, iow};

/// A broken-down UTC time, as `struct rtc_time` holds it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RtcTime {
    pub tm_sec: libc::c_int,
    pub tm_min: libc::c_int,
    pub tm_hour: libc::c_int,
    pub tm_mday: libc::c_int,
    /// 0 to 11.
    pub tm_mon: libc::c_int,
    /// Years since 1900.
    pub tm_year: libc::c_int,
    pub tm_wday: libc::c_int,
    pub tm_yday: libc::c_int,
    pub tm_isdst: libc::c_int,
}

/// `RTC_RD_TIME`: `_IOR('p', 0x09, struct rtc_time)`.
const RTC_RD_TIME: u32 = ior(b'p', 0x09, size_of::<RtcTime>());
/// `RTC_SET_TIME`: `_IOW('p', 0x0a, struct rtc_time)`.
const RTC_SET_TIME: u32 = iow(b'p', 0x0a, size_of::<RtcTime>());

/// `RTC_RD_TIME`: the clock's time.
pub fn read_time(fd: impl AsFd) -> io::Result<RtcTime> {
    let mut t = RtcTime::default();
    ioctl::read(fd, RTC_RD_TIME, &mut t)?;
    Ok(t)
}

/// `RTC_SET_TIME`: sets the clock.
pub fn set_time(fd: impl AsFd, time: &RtcTime) -> io::Result<()> {
    ioctl::write(fd, RTC_SET_TIME, time).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_numbers_match_linux_headers() {
        assert_eq!(RTC_RD_TIME, 0x8024_7009);
        assert_eq!(RTC_SET_TIME, 0x4024_700a);
        let file = tempfile::tempfile().unwrap();
        assert!(read_time(&file).is_err());
        assert!(set_time(&file, &RtcTime::default()).is_err());
    }
}
