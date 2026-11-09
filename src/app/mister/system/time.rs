//! Clock, NTP and RTC status and actions.
//!
//! MiSTer Linux runs `ntpd -g` at boot. Boards without the RTC add-on
//! start at 1970 until ntpd steps the clock, and TLS (the updater, the
//! scrapers) fails until then. The kernel has RTC drivers with
//! `RTC_HCTOSYS` (the RTC sets the clock at boot) but not `RTC_SYSTOHC`,
//! so the RTC is only written by an explicit `hwclock -w`; the Scripts'
//! `rtc.sh` runs `ntpdate` then remounts the root read-write for
//! `hwclock -wu`. Natively, without a shell:
//!
//! * [`clock_status`]: the time, whether it is plausible (year 2000 or
//!   later), the kernel's synchronization state (`adjtimex(2)`: not
//!   synchronized while `TIME_ERROR` or `STA_UNSYNC`), the RTC and
//!   whether ntpd runs.
//! * [`sync_now`]: "Sync clock now": one SNTP request (RFC 4330) to
//!   `0.pool.ntp.org` (as `rtc.sh`), then the clock is stepped
//!   (`clock_settime`). Blocking (DNS and one UDP exchange, bounded by
//!   the timeout): call it on the menu's worker.
//! * [`save_to_rtc`]: "Save to RTC": `ioctl(RTC_SET_TIME)` on
//!   `/dev/rtc0` in UTC, as `hwclock -wu`; no remount is needed (the
//!   script's is not).
//! * [`wait_for_plausible_clock`]: what the updater calls before HTTPS: it
//!   sleeps on a `timerfd` with `TFD_TIMER_CANCEL_ON_SET`, which the
//!   kernel wakes when the clock is stepped (ntpd's first sync), with a
//!   timeout; no polling, `ntp.conf` is never rewritten.
//!
//! Cost: nothing until a menu calls these; the status is one `adjtimex`,
//! a stat of `/dev/rtc0`, one `ioctl` and `ntpd`'s pid file (one scan of
//! `/proc`, about 100 `comm` reads in RAM, when it does not name an
//! `ntpd`). Sync: one DNS lookup and one 48-byte UDP exchange.

use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::Roots;
use super::worker::{Ready, Source, WorkerContext};

/// The server `rtc.sh` queries.
pub const NTP_SERVER: &str = "0.pool.ntp.org";
/// The RTC device, under `/`.
pub const RTC_DEVICE: &str = "dev/rtc0";

/// 2000-01-01T00:00:00Z: earlier times mean the clock was never set
/// (`update.sh` and Downloader use the same test).
pub const PLAUSIBLE_SINCE: u64 = 946_684_800;

/// Seconds from 1900-01-01 (NTP era 0) to 1970-01-01.
const NTP_UNIX_OFFSET: u64 = 2_208_988_800;

/// Whether the clock has been set (year 2000 or later).
pub fn is_plausible(now: SystemTime) -> bool {
    now.duration_since(UNIX_EPOCH)
        .is_ok_and(|d| d.as_secs() >= PLAUSIBLE_SINCE)
}

/// The kernel's NTP state (`adjtimex(2)` with no change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSync {
    /// The clock state returned by `adjtimex` (`TIME_OK`...`TIME_ERROR`).
    pub state: i32,
    /// `timex.status` (`STA_*` flags).
    pub status: i32,
    /// Maximum and estimated error, microseconds.
    pub max_error_us: i64,
    pub est_error_us: i64,
}

impl ClockSync {
    /// Synchronized: neither `TIME_ERROR` nor `STA_UNSYNC`.
    pub fn synchronized(&self) -> bool {
        self.state != libc::TIME_ERROR && self.status & libc::STA_UNSYNC == 0
    }
}

/// Reads the kernel's synchronization state (no privilege needed).
pub fn clock_sync() -> io::Result<ClockSync> {
    // SAFETY: an all-zero timex (modes 0) only reads the state.
    unsafe {
        let mut tx: libc::timex = std::mem::zeroed();
        let state = libc::adjtimex(&mut tx);
        if state < 0 {
            return Err(io::Error::last_os_error());
        }
        #[allow(clippy::unnecessary_cast)]
        Ok(ClockSync {
            state,
            status: tx.status as i32,
            max_error_us: tx.maxerror as i64,
            est_error_us: tx.esterror as i64,
        })
    }
}

/// A broken-down UTC time, as `struct rtc_time` holds it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | nr as u32
}
/// `RTC_RD_TIME`: `_IOR('p', 0x09, struct rtc_time)`.
const RTC_RD_TIME: u32 = ioc(2, b'p', 0x09, size_of::<RtcTime>());
/// `RTC_SET_TIME`: `_IOW('p', 0x0a, struct rtc_time)`.
const RTC_SET_TIME: u32 = ioc(1, b'p', 0x0a, size_of::<RtcTime>());

/// Days from 1970-01-01 to a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl RtcTime {
    /// The UTC broken-down time of a Unix time (`gmtime`).
    pub fn from_unix(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        // civil_from_days
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        let yday = days - days_from_civil(y, 1, 1);
        RtcTime {
            tm_sec: (rem % 60) as libc::c_int,
            tm_min: (rem / 60 % 60) as libc::c_int,
            tm_hour: (rem / 3600) as libc::c_int,
            tm_mday: d as libc::c_int,
            tm_mon: (m - 1) as libc::c_int,
            tm_year: (y - 1900) as libc::c_int,
            // 1970-01-01 was a Thursday
            tm_wday: (days + 4).rem_euclid(7) as libc::c_int,
            tm_yday: yday as libc::c_int,
            tm_isdst: 0,
        }
    }

    /// The Unix time of this UTC broken-down time (`timegm`).
    pub fn to_unix(&self) -> i64 {
        let days = days_from_civil(
            i64::from(self.tm_year) + 1900,
            i64::from(self.tm_mon) + 1,
            i64::from(self.tm_mday),
        );
        days * 86_400
            + i64::from(self.tm_hour) * 3600
            + i64::from(self.tm_min) * 60
            + i64::from(self.tm_sec)
    }
}

/// `/dev/rtc0` in `roots`.
pub fn rtc_device(roots: &Roots) -> PathBuf {
    roots.root.join(RTC_DEVICE)
}

/// Reads the RTC (UTC) as a Unix time.
pub fn read_rtc(device: &Path) -> io::Result<i64> {
    let file = std::fs::File::open(device)?;
    let mut t = RtcTime::default();
    crate::app::mister::sys::ioctl_ptr(&file, RTC_RD_TIME, &mut t)?;
    Ok(t.to_unix())
}

/// "Save to RTC": writes the current time to the RTC in UTC, as
/// `hwclock -wu`. Refused while the clock is not plausible (it would
/// write 1970).
pub fn save_to_rtc(device: &Path) -> io::Result<()> {
    let now = SystemTime::now();
    if !is_plausible(now) {
        return Err(io::Error::other("the clock is not set"));
    }
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let file = std::fs::OpenOptions::new().write(true).open(device)?;
    let mut t = RtcTime::from_unix(secs);
    crate::app::mister::sys::ioctl_ptr(&file, RTC_SET_TIME, &mut t)?;
    log::info!("MiSTer: RTC set to {secs}");
    Ok(())
}

/// Whether an `ntpd` process runs (`/proc/<pid>/comm`).
///
/// Performance (wave 6, I): the `ntpd` of `S49ntp` writes its pid to
/// `/var/run/ntpd.pid`; when that process is an `ntpd`, two small reads
/// answer. Otherwise (no pid file, a stale one, an `ntpd` started
/// without `-p`), `/proc` is scanned as before, reading only `comm` and
/// stopping at the first `ntpd`: the same answer either way.
pub fn ntpd_running(roots: &Roots) -> bool {
    let mut buf = [0u8; 80];
    let from_pid_file = std::fs::read_to_string(roots.map(super::services::NTPD_PID))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .is_some_and(|pid| {
            let comm = roots.proc_dir.join(pid.to_string()).join("comm");
            super::services::read_comm(&comm, &mut buf) == Some("ntpd")
        });
    from_pid_file || super::services::any_process_named(roots, &["ntpd"])
}

/// What the time menu shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockStatus {
    pub now: SystemTime,
    /// Year 2000 or later.
    pub plausible: bool,
    /// `None` when `adjtimex` failed.
    pub sync: Option<ClockSync>,
    /// Whether `/dev/rtc0` exists (an RTC board is fitted).
    pub rtc_present: bool,
    /// The RTC's time (Unix, UTC), when it could be read.
    pub rtc_time: Option<i64>,
    pub ntpd_running: bool,
}

impl ClockStatus {
    /// "Save to RTC" is offered: an RTC, and a clock known to be right.
    pub fn can_save_to_rtc(&self) -> bool {
        self.rtc_present && self.plausible && self.sync.is_some_and(|s| s.synchronized())
    }
}

/// Collects the clock status.
pub fn clock_status(roots: &Roots) -> ClockStatus {
    let now = SystemTime::now();
    let device = rtc_device(roots);
    let rtc_present = device.exists();
    ClockStatus {
        now,
        plausible: is_plausible(now),
        sync: clock_sync().ok(),
        rtc_present,
        rtc_time: if rtc_present {
            read_rtc(&device).ok()
        } else {
            None
        },
        ntpd_running: ntpd_running(roots),
    }
}

/// An NTP timestamp (seconds since 1900 and a 32-bit fraction) as Unix
/// seconds. Timestamps with the high bit clear are in era 1 (after
/// 2036-02-07), as RFC 4330 section 3 recommends.
pub fn ntp_to_unix(ts: u64) -> f64 {
    let secs = ts >> 32;
    let frac = (ts & 0xFFFF_FFFF) as f64 / 4_294_967_296.0;
    let secs = if secs & 0x8000_0000 == 0 {
        secs + (1 << 32)
    } else {
        secs
    };
    (secs as f64 - NTP_UNIX_OFFSET as f64) + frac
}

/// Unix seconds as an NTP timestamp (era wrap included).
pub fn unix_to_ntp(unix: f64) -> u64 {
    let t = unix + NTP_UNIX_OFFSET as f64;
    let secs = t.floor();
    let frac = ((t - secs) * 4_294_967_296.0) as u64 & 0xFFFF_FFFF;
    (((secs as u64) & 0xFFFF_FFFF) << 32) | frac
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The SNTP client request: version 4, client mode, transmit timestamp
/// `t1` (which the server echoes as originate timestamp).
pub fn sntp_request(t1: u64) -> [u8; 48] {
    let mut p = [0u8; 48];
    p[0] = 4 << 3 | 3;
    p[40..48].copy_from_slice(&t1.to_be_bytes());
    p
}

/// A checked SNTP reply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SntpReply {
    /// Server receive and transmit times (NTP timestamps).
    pub receive: u64,
    pub transmit: u64,
    pub stratum: u8,
}

/// Why an SNTP reply is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SntpError {
    Short,
    /// Not a server reply (mode 4), or an unknown version.
    NotAServer,
    /// Kiss-o'-death (stratum 0) or unsynchronized (stratum 16 and more,
    /// leap indicator 3).
    Unsynchronized,
    /// The originate timestamp is not the one sent (a stray or forged
    /// packet).
    Mismatch,
    /// A zero transmit timestamp.
    NoTime,
}

/// Checks a reply to [`sntp_request`] (RFC 4330 section 5).
pub fn parse_sntp_reply(p: &[u8], t1: u64) -> Result<SntpReply, SntpError> {
    if p.len() < 48 {
        return Err(SntpError::Short);
    }
    let li = p[0] >> 6;
    let vn = (p[0] >> 3) & 7;
    let mode = p[0] & 7;
    if mode != 4 || !(3..=4).contains(&vn) {
        return Err(SntpError::NotAServer);
    }
    let stratum = p[1];
    if li == 3 || stratum == 0 || stratum >= 16 {
        return Err(SntpError::Unsynchronized);
    }
    let ts = |at: usize| u64::from_be_bytes(p[at..at + 8].try_into().expect("8 bytes"));
    if ts(24) != t1 {
        return Err(SntpError::Mismatch);
    }
    let transmit = ts(40);
    if transmit == 0 {
        return Err(SntpError::NoTime);
    }
    Ok(SntpReply {
        receive: ts(32),
        transmit,
        stratum,
    })
}

/// The clock offset (seconds to add) and round-trip delay of an exchange:
/// `((T2 - T1) + (T3 - T4)) / 2` and `(T4 - T1) - (T3 - T2)`.
pub fn offset_and_delay(t1: f64, reply: &SntpReply, t4: f64) -> (f64, f64) {
    let t2 = ntp_to_unix(reply.receive);
    let t3 = ntp_to_unix(reply.transmit);
    (((t2 - t1) + (t3 - t4)) / 2.0, (t4 - t1) - (t3 - t2))
}

/// One SNTP exchange with `server` (`host` or `host:port`, port 123 by
/// default): returns the offset of the local clock, in seconds (add it).
/// Each resolved address is tried until one answers within `timeout`.
pub fn sntp_query(server: &str, timeout: Duration) -> io::Result<f64> {
    let addrs: Vec<SocketAddr> = if server.contains(':') {
        server.to_socket_addrs()?.collect()
    } else {
        (server, 123).to_socket_addrs()?.collect()
    };
    let mut last = io::Error::new(io::ErrorKind::NotFound, format!("{server}: no address"));
    for addr in addrs.into_iter().filter(SocketAddr::is_ipv4) {
        match query_addr(addr, timeout) {
            Ok(offset) => return Ok(offset),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn query_addr(addr: SocketAddr, timeout: Duration) -> io::Result<f64> {
    let socket = UdpSocket::bind(("0.0.0.0", 0))?;
    socket.connect(addr)?;
    let deadline = Instant::now() + timeout;
    let t1 = now_unix();
    let t1_ntp = unix_to_ntp(t1);
    socket.send(&sntp_request(t1_ntp))?;
    let mut buf = [0u8; 128];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no NTP reply"));
        }
        socket.set_read_timeout(Some(left))?;
        let n = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "no NTP reply"));
            }
            Err(e) => return Err(e),
        };
        let t4 = now_unix();
        match parse_sntp_reply(&buf[..n], t1_ntp) {
            Ok(reply) => return Ok(offset_and_delay(t1, &reply, t4).0),
            // a stray datagram: keep waiting for ours
            Err(SntpError::Mismatch) => {}
            Err(e) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("NTP reply refused: {e:?}"),
                ));
            }
        }
    }
}

/// Steps the clock by `offset` seconds (`clock_settime`, needs root).
#[allow(deprecated)] // 32-bit time_t on 32-bit musl, until 2038
pub fn step_clock(offset: f64) -> io::Result<()> {
    let target = now_unix() + offset;
    if !target.is_finite() || target < 0.0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid time"));
    }
    // SAFETY: all-zero is a valid timespec (it has padding fields on
    // 32-bit musl).
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    ts.tv_sec = target.floor() as libc::time_t;
    ts.tv_nsec = ((target - target.floor()) * 1e9) as _;
    // SAFETY: `ts` is a valid timespec.
    if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &ts) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// "Sync clock now": queries `server` (see [`sntp_query`]) and steps the
/// clock. Returns the correction applied, in seconds. ntpd keeps running
/// and disciplines the clock from there.
pub fn sync_now(server: &str, timeout: Duration) -> io::Result<f64> {
    let offset = sntp_query(server, timeout)?;
    step_clock(offset)?;
    log::info!("MiSTer: clock stepped by {offset:.3} s from {server}");
    Ok(offset)
}

/// A `timerfd` the kernel makes readable when the realtime clock is set
/// (stepped), not when it advances (`TFD_TIMER_CANCEL_ON_SET` on an
/// absolute timer in the far future).
pub struct ClockSetWatch {
    fd: OwnedFd,
}

impl ClockSetWatch {
    pub fn open() -> io::Result<Self> {
        // SAFETY: plain system call; the result is checked.
        let fd = unsafe {
            libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK)
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let watch = Self {
            // SAFETY: a new descriptor owned by nobody else.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
        };
        watch.arm()?;
        Ok(watch)
    }

    #[allow(deprecated)] // 32-bit time_t on 32-bit musl
    fn arm(&self) -> io::Result<()> {
        // SAFETY: all-zero itimerspec is valid; the fd is a timerfd.
        unsafe {
            let mut spec: libc::itimerspec = std::mem::zeroed();
            spec.it_value.tv_sec = libc::time_t::MAX;
            let r = libc::timerfd_settime(
                self.fd.as_raw_fd(),
                libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET,
                &spec,
                std::ptr::null_mut(),
            );
            if r != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    /// The fd to poll for `POLLIN`.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// After a wake-up: consumes the event (`ECANCELED`) and re-arms.
    pub fn rearm(&self) -> io::Result<()> {
        let mut buf = 0u64;
        // SAFETY: reads 8 bytes into a valid u64.
        let _ = unsafe {
            libc::read(
                self.fd.as_raw_fd(),
                (&mut buf as *mut u64).cast(),
                size_of::<u64>(),
            )
        };
        self.arm()
    }
}

/// What [`wait_for_plausible_clock`] ended with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockWait {
    /// The clock is set (now or after a step).
    Plausible,
    TimedOut,
    /// The worker is being stopped.
    Stopped,
}

/// Waits, on a worker, until the clock is plausible (ntpd stepped it),
/// at most `timeout`. Event-driven: sleeps on a [`ClockSetWatch`].
pub fn wait_for_plausible_clock<T>(
    ctx: &WorkerContext<T>,
    timeout: Duration,
) -> io::Result<ClockWait> {
    if is_plausible(SystemTime::now()) {
        return Ok(ClockWait::Plausible);
    }
    let watch = ClockSetWatch::open()?;
    let deadline = Instant::now() + timeout;
    loop {
        // checked after arming, so a step in between is not missed
        if is_plausible(SystemTime::now()) {
            return Ok(ClockWait::Plausible);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(ClockWait::TimedOut);
        }
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        match ctx.wait_timeout(&[Source::readable(watch.fd())], ms)? {
            Ready::Stop => return Ok(ClockWait::Stopped),
            Ready::Timeout => {}
            Ready::Sources(_) => watch.rearm()?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtc_time_conversions() {
        let t = RtcTime::from_unix(0);
        assert_eq!(
            t,
            RtcTime {
                tm_sec: 0,
                tm_min: 0,
                tm_hour: 0,
                tm_mday: 1,
                tm_mon: 0,
                tm_year: 70,
                tm_wday: 4,
                tm_yday: 0,
                tm_isdst: 0
            }
        );
        // 2024-02-29T12:34:56Z, a Thursday, day 59 of a leap year
        let t = RtcTime::from_unix(1_709_210_096);
        assert_eq!(
            (
                t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec
            ),
            (124, 1, 29, 12, 34, 56)
        );
        assert_eq!((t.tm_wday, t.tm_yday), (4, 59));
        assert_eq!(t.to_unix(), 1_709_210_096);
        // the same as glibc's gmtime_r over a range
        for secs in (0..4_102_444_800i64).step_by(7_777_777) {
            let ours = RtcTime::from_unix(secs);
            let tt = secs as libc::time_t;
            // SAFETY: valid pointers.
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            #[allow(deprecated)]
            // SAFETY: valid pointers.
            unsafe {
                libc::gmtime_r(&tt, &mut tm)
            };
            if cfg!(target_pointer_width = "32") && secs > i64::from(i32::MAX) {
                continue;
            }
            assert_eq!(
                (
                    ours.tm_year,
                    ours.tm_mon,
                    ours.tm_mday,
                    ours.tm_wday,
                    ours.tm_yday
                ),
                (tm.tm_year, tm.tm_mon, tm.tm_mday, tm.tm_wday, tm.tm_yday),
                "{secs}"
            );
            assert_eq!(ours.to_unix(), secs);
        }
        assert_eq!(size_of::<RtcTime>(), 36);
        assert_eq!(RTC_RD_TIME, 0x8024_7009);
        assert_eq!(RTC_SET_TIME, 0x4024_700A);
    }

    #[test]
    fn plausibility() {
        assert!(!is_plausible(UNIX_EPOCH));
        assert!(!is_plausible(
            UNIX_EPOCH + Duration::from_secs(PLAUSIBLE_SINCE - 1)
        ));
        assert!(is_plausible(
            UNIX_EPOCH + Duration::from_secs(PLAUSIBLE_SINCE)
        ));
        assert!(is_plausible(SystemTime::now()));
    }

    #[test]
    fn adjtimex_reads_the_state() {
        let s = clock_sync().unwrap();
        assert!((0..=5).contains(&s.state));
        let unsynced = ClockSync {
            state: libc::TIME_ERROR,
            status: 0,
            max_error_us: 0,
            est_error_us: 0,
        };
        assert!(!unsynced.synchronized());
        let flag = ClockSync {
            state: 0,
            status: libc::STA_UNSYNC,
            ..unsynced
        };
        assert!(!flag.synchronized());
        assert!(ClockSync { status: 0, ..flag }.synchronized());
    }

    #[test]
    fn rtc_and_ntpd_status() {
        let t = tempfile::tempdir().unwrap();
        let r = Roots::under(t.path());
        std::fs::create_dir_all(r.proc_dir.join("1")).unwrap();
        std::fs::write(r.proc_dir.join("1/comm"), "init\n").unwrap();
        std::fs::create_dir_all(r.proc_dir.join("self")).unwrap();
        let s = clock_status(&r);
        assert!(!s.rtc_present && s.rtc_time.is_none() && !s.ntpd_running);
        assert!(!s.can_save_to_rtc());
        std::fs::create_dir_all(r.proc_dir.join("412")).unwrap();
        std::fs::write(r.proc_dir.join("412/comm"), "ntpd\n").unwrap();
        assert!(ntpd_running(&r));
        // a regular file is not an RTC: the ioctls fail
        std::fs::create_dir_all(r.root.join("dev")).unwrap();
        std::fs::write(rtc_device(&r), "").unwrap();
        let s = clock_status(&r);
        assert!(s.rtc_present && s.rtc_time.is_none());
        assert!(save_to_rtc(&rtc_device(&r)).is_err());
        assert!(read_rtc(&rtc_device(&r)).is_err());
        let ok = ClockStatus {
            sync: Some(ClockSync {
                state: 0,
                status: 0,
                max_error_us: 0,
                est_error_us: 0,
            }),
            plausible: true,
            ..s
        };
        assert!(ok.can_save_to_rtc());
    }

    #[test]
    fn ntpd_is_found_from_its_pid_file_or_by_a_scan() {
        let t = tempfile::tempdir().unwrap();
        let r = Roots::under(t.path());
        let add = |pid: u32, comm: &str| {
            std::fs::create_dir_all(r.proc_dir.join(pid.to_string())).unwrap();
            std::fs::write(r.proc_dir.join(format!("{pid}/comm")), format!("{comm}\n")).unwrap();
        };
        let pid_file = r.map(super::super::services::NTPD_PID);
        std::fs::create_dir_all(pid_file.parent().unwrap()).unwrap();
        add(1, "init");
        add(30, "sshd");
        // a stale pid file (another process now): the scan answers
        std::fs::write(&pid_file, "30\n").unwrap();
        assert!(!ntpd_running(&r));
        add(412, "ntpd");
        assert!(ntpd_running(&r));
        // the pid file names it
        std::fs::write(&pid_file, "412\n").unwrap();
        assert!(ntpd_running(&r));
        // the pid file names a process gone: the scan finds none
        std::fs::remove_dir_all(r.proc_dir.join("412")).unwrap();
        assert!(!ntpd_running(&r));
        std::fs::write(&pid_file, "garbage").unwrap();
        assert!(!ntpd_running(&r));
    }

    #[test]
    fn ntp_timestamps() {
        let t = unix_to_ntp(1_709_210_096.5);
        assert_eq!(t >> 32, 1_709_210_096 + NTP_UNIX_OFFSET);
        assert_eq!(t & 0xFFFF_FFFF, 0x8000_0000);
        assert_eq!(ntp_to_unix(t), 1_709_210_096.5);
        // after 2036 (era 1): the high bit is clear
        let late = 2_200_000_000.25;
        assert_eq!(ntp_to_unix(unix_to_ntp(late)), late);
    }

    fn reply(t1: u64, receive: f64, transmit: f64) -> [u8; 48] {
        let mut p = [0u8; 48];
        p[0] = 4 << 3 | 4;
        p[1] = 2;
        p[24..32].copy_from_slice(&t1.to_be_bytes());
        p[32..40].copy_from_slice(&unix_to_ntp(receive).to_be_bytes());
        p[40..48].copy_from_slice(&unix_to_ntp(transmit).to_be_bytes());
        p
    }

    #[test]
    fn sntp_packets() {
        let t1 = unix_to_ntp(100.0);
        let req = sntp_request(t1);
        assert_eq!(req[0], 0x23);
        assert_eq!(&req[40..48], &t1.to_be_bytes());
        let ok = reply(t1, 1100.0, 1100.5);
        let r = parse_sntp_reply(&ok, t1).unwrap();
        assert_eq!(r.stratum, 2);
        // sent at 100, server 1100..1100.5, received at 101: 1000 s late
        let (offset, delay) = offset_and_delay(100.0, &r, 101.0);
        assert!((offset - 999.75).abs() < 1e-6, "{offset}");
        assert!((delay - 0.5).abs() < 1e-6, "{delay}");

        assert_eq!(parse_sntp_reply(&ok[..47], t1), Err(SntpError::Short));
        assert_eq!(parse_sntp_reply(&ok, t1 + 1), Err(SntpError::Mismatch));
        let mut p = ok;
        p[0] = 4 << 3 | 3;
        assert_eq!(parse_sntp_reply(&p, t1), Err(SntpError::NotAServer));
        let mut p = ok;
        p[1] = 0;
        assert_eq!(parse_sntp_reply(&p, t1), Err(SntpError::Unsynchronized));
        let mut p = ok;
        p[0] |= 3 << 6;
        assert_eq!(parse_sntp_reply(&p, t1), Err(SntpError::Unsynchronized));
        let mut p = ok;
        p[40..48].fill(0);
        assert_eq!(parse_sntp_reply(&p, t1), Err(SntpError::NoTime));
    }

    #[test]
    fn sntp_exchange_with_a_local_server() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let th = std::thread::spawn(move || {
            let mut buf = [0u8; 48];
            let (_, from) = server.recv_from(&mut buf).unwrap();
            let t1 = u64::from_be_bytes(buf[40..48].try_into().unwrap());
            // a stray packet first, then the reply 50 s ahead
            server.send_to(&reply(t1 ^ 1, 0.0, 1.0), from).unwrap();
            let now = now_unix() + 50.0;
            server.send_to(&reply(t1, now, now), from).unwrap();
        });
        let offset = sntp_query(&addr.to_string(), Duration::from_secs(5)).unwrap();
        th.join().unwrap();
        assert!((offset - 50.0).abs() < 1.0, "{offset}");
        // nobody answers
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        let e = sntp_query(
            &silent.local_addr().unwrap().to_string(),
            Duration::from_millis(50),
        )
        .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn waits_on_clock_steps_only() {
        let w = ClockSetWatch::open().unwrap();
        let mut pfd = libc::pollfd {
            fd: w.fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        assert_eq!(unsafe { libc::poll(&mut pfd, 1, 0) }, 0);
        w.rearm().unwrap();
        // the host's clock is set: no wait at all
        let worker = super::super::worker::Worker::spawn("clock-test", None, |ctx| {
            ctx.post(wait_for_plausible_clock(ctx, Duration::from_secs(1)).unwrap());
        })
        .unwrap();
        let mut r = None;
        for _ in 0..500 {
            r = worker.take();
            if r.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(r, Some(ClockWait::Plausible));
    }
}
