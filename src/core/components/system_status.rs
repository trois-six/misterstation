//! Battery and network state for the `batocera` theme dialect
//! (`batteryIcon`, `batteryText`, `networkIcon` elements and the
//! `{global:battery}`, `{global:batteryLevel}`, `{global:network}`
//! bindings; Batocera's `Utils::Platform::queryBatteryInformation` /
//! `queryIPAddress`).
//!
//! Not an ES file. Read on demand only (nothing runs unless a theme shows
//! one of these elements or binds one of these values) and cached for a
//! few seconds: a reading is one or two small files of `/sys` or `/proc`
//! (no SD card access), done on the UI thread when frames run anyway, so
//! an idle screen never wakes up for them. The window's network and
//! battery indicator also reads them when the kernel reports a change
//! ([`events`]).

use std::cell::Cell;
use std::time::{Duration, Instant};

/// How long a reading is reused.
const TTL: Duration = Duration::from_secs(10);

/// `BatteryInformation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatteryInfo {
    pub has_battery: bool,
    /// 0-100.
    pub level: i32,
    pub is_charging: bool,
}

thread_local! {
    static BATTERY: Cell<Option<(Instant, BatteryInfo)>> = const { Cell::new(None) };
    static NETWORK: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
    static IP: std::cell::RefCell<Option<(Instant, Option<String>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Reads the first battery of `root` (`/sys/class/power_supply`): a
/// `type` of `Battery` with a `capacity`.
pub fn read_battery(root: &str) -> BatteryInfo {
    let Ok(dir) = std::fs::read_dir(root) else {
        return BatteryInfo::default();
    };
    let mut names: Vec<_> = dir.filter_map(|e| e.ok().map(|e| e.path())).collect();
    names.sort();
    for path in names {
        let read = |f: &str| std::fs::read_to_string(path.join(f)).ok();
        if read("type").is_none_or(|t| t.trim() != "Battery") {
            continue;
        }
        let Some(capacity) = read("capacity").and_then(|c| c.trim().parse::<i32>().ok()) else {
            continue;
        };
        let status = read("status").unwrap_or_default();
        return BatteryInfo {
            has_battery: true,
            level: capacity.clamp(0, 100),
            is_charging: matches!(status.trim(), "Charging" | "Full"),
        };
    }
    BatteryInfo::default()
}

/// The backlight Batocera's brightness box follows (upstream 7f5010e5):
/// the first one of `root` (`/sys/class/backlight`), in name order (the
/// order `batocera-brightness` and the BRIGHTNESS rows use), whose
/// `max_brightness` is above 0: its `brightness` file and that maximum.
#[must_use]
pub fn first_backlight(root: &str) -> Option<(std::path::PathBuf, i32)> {
    let mut dirs: Vec<_> = std::fs::read_dir(root)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    dirs.sort();
    dirs.into_iter().find_map(|dir| {
        let max = std::fs::read_to_string(dir.join("max_brightness"))
            .ok()?
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|&max| max > 0)?;
        Some((dir.join("brightness"), max))
    })
}

/// The level of a backlight in percent, rounded (Batocera's
/// `BrightnessInfoComponent::getLevel`); `-1` when it cannot be read or is
/// 0: a backlight at 0 is a screen turned off (suspend), not a level to
/// show.
#[must_use]
pub fn backlight_level(path: &std::path::Path, max: i32) -> i32 {
    let value = std::fs::read_to_string(path)
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(0);
    if value <= 0 || max <= 0 {
        return -1;
    }
    i32::try_from((value * 100 + i64::from(max) / 2) / i64::from(max)).unwrap_or(i32::MAX)
}

/// Whether `/proc/net/route` text has a default route (destination 0 on an
/// interface that is up).
pub fn has_default_route(route: &str) -> bool {
    route.lines().skip(1).any(|line| {
        let mut f = line.split_whitespace();
        let (_iface, dest) = (f.next(), f.next());
        let flags = f.nth(1).and_then(|x| u32::from_str_radix(x, 16).ok());
        dest == Some("00000000") && flags.is_some_and(|fl| fl & 1 != 0)
    })
}

/// The battery state, cached for a few seconds.
pub fn battery() -> BatteryInfo {
    BATTERY.with(|c| match c.get() {
        Some((at, info)) if at.elapsed() < TTL => info,
        _ => battery_now(),
    })
}

/// The battery state read now (a change was reported), cached again.
pub fn battery_now() -> BatteryInfo {
    let info = read_battery("/sys/class/power_supply");
    BATTERY.with(|c| c.set(Some((Instant::now(), info))));
    info
}

/// Whether the device is connected to a network (a default route),
/// cached for a few seconds.
pub fn network_connected() -> bool {
    NETWORK.with(|c| match c.get() {
        Some((at, up)) if at.elapsed() < TTL => up,
        _ => network_connected_now(),
    })
}

/// The network state read now (a change was reported), cached again.
pub fn network_connected_now() -> bool {
    let up = std::fs::read_to_string("/proc/net/route")
        .map(|r| has_default_route(&r))
        .unwrap_or(false);
    NETWORK.with(|c| c.set(Some((Instant::now(), up))));
    up
}

/// Batocera's `Platform::queryIPAddress` (upstream 44d7861a): the
/// address of the interfaces that are up and running, loopback excluded,
/// IPv4 first: the first IPv4 address that is neither unspecified,
/// broadcast, `127/8` nor multicast, a configured one preferred to a
/// link-local one (`169.254/16`); else the first IPv6 address that is
/// neither unspecified, loopback, multicast nor link-local.
#[must_use]
pub fn pick_ip_address(list: &[crate::core::sys::ifaddrs::IfAddr]) -> Option<std::net::IpAddr> {
    use std::net::IpAddr;
    const UP_RUNNING: u32 = (libc::IFF_UP | libc::IFF_RUNNING).cast_unsigned();
    let mut active = list.iter().filter(|a| {
        a.flags & UP_RUNNING == UP_RUNNING && a.flags & libc::IFF_LOOPBACK.cast_unsigned() == 0
    });
    let mut link_local = None;
    for a in active.clone() {
        if let IpAddr::V4(v4) = a.addr {
            if v4.is_unspecified() || v4.is_broadcast() || v4.is_loopback() || v4.is_multicast() {
                continue;
            }
            if !v4.is_link_local() {
                return Some(a.addr);
            }
            link_local.get_or_insert(a.addr);
        }
    }
    if link_local.is_some() {
        return link_local;
    }
    active.find_map(|a| match a.addr {
        IpAddr::V6(v6)
            if !v6.is_unspecified()
                && !v6.is_loopback()
                && !v6.is_multicast()
                && (v6.segments()[0] & 0xffc0) != 0xfe80 =>
        {
            Some(a.addr)
        }
        _ => None,
    })
}

/// Batocera's `ApiSystem::getIpAddress() != "NOT CONNECTED"`, the check of
/// the actions that need a network (the theme installer's `checkNetwork`,
/// the system view's `cheevos` action): [`pick_ip_address`] finds one
/// (`getifaddrs`: one netlink request, no file). Read when the action
/// runs, not cached. True when the addresses can't be read (the action's
/// own download then tells).
pub fn ip_address_connected() -> bool {
    match crate::core::sys::ifaddrs::list() {
        Ok(list) => pick_ip_address(&list).is_some(),
        // unknown: let the download tell
        Err(_) => true,
    }
}

/// Batocera's `Platform::queryIPAddress`: [`pick_ip_address`] as text;
/// `None` without one (or when the addresses can't be read).
pub fn query_ip_address() -> Option<String> {
    let list = crate::core::sys::ifaddrs::list().ok()?;
    pick_ip_address(&list).map(|a| a.to_string())
}

/// [`query_ip_address`], cached for a few seconds (the theme binding
/// `{global:ip}`).
#[must_use]
pub fn ip_address() -> Option<String> {
    IP.with_borrow(|c| match c {
        Some((at, ip)) if at.elapsed() < TTL => Some(ip.clone()),
        _ => None,
    })
    .unwrap_or_else(ip_address_now)
}

/// [`query_ip_address`] read now (a change was reported), cached again.
#[must_use]
pub fn ip_address_now() -> Option<String> {
    let ip = query_ip_address();
    IP.with_borrow_mut(|c| *c = Some((Instant::now(), ip.clone())));
    ip
}

/// The kernel's change reports for the window's network and battery
/// indicator (Linux): netlink sockets the main loop's wait watches
/// (`core::wait_fds`), instead of reading the states on a timer.
///
/// * Network: a `NETLINK_ROUTE` socket in the link, IPv4 address and IPv4
///   route groups. A default route added or removed, an address added or
///   removed, or a link changed (up, down, carrier; not the wireless
///   extension events Wi-Fi drivers send around scans) is a change.
/// * Battery: a `NETLINK_KOBJECT_UEVENT` socket in the kernel's group: a
///   uevent of a `power_supply` device (battery level or status, charger
///   plugged in or out) is a change. Other devices' uevents (hotplug) are
///   read and dropped.
///
/// Messages are read into a buffer on the stack (no allocation); a lost
/// message (`ENOBUFS`, a truncated one) counts as a change.
#[cfg(target_os = "linux")]
pub mod events {
    use std::io;
    use std::os::fd::{BorrowedFd, OwnedFd};

    use rustix::io::Errno;
    use rustix::net::RecvFlags;

    use crate::core::sys::{self, Netlink};
    use crate::core::wait_fds::Seen;

    const RTMGRP_LINK: u32 = 0x1;
    const RTMGRP_IPV4_IFADDR: u32 = 0x10;
    const RTMGRP_IPV4_ROUTE: u32 = 0x40;
    /// The kernel's uevent multicast group.
    const UEVENT_KERNEL_GROUP: u32 = 1;

    const NLMSG_OVERRUN: u16 = 4;
    const RTM_NEWLINK: u16 = 16;
    const RTM_DELLINK: u16 = 17;
    const RTM_NEWADDR: u16 = 20;
    const RTM_DELADDR: u16 = 21;
    const RTM_NEWROUTE: u16 = 24;
    const RTM_DELROUTE: u16 = 25;
    /// `IFLA_WIRELESS`: a wireless extension event carried by `RTM_NEWLINK`.
    const IFLA_WIRELESS: u16 = 11;
    /// `NLA_TYPE_MASK`.
    const NLA_TYPE_MASK: u16 = 0x3fff;

    /// `sizeof(struct nlmsghdr)`.
    const NLMSG_HDRLEN: usize = 16;
    /// `sizeof(struct ifinfomsg)`.
    const IFINFOMSG_LEN: usize = 16;

    /// The network changes socket.
    pub fn route_socket() -> io::Result<OwnedFd> {
        sys::netlink_socket(
            Netlink::Route,
            RTMGRP_LINK | RTMGRP_IPV4_IFADDR | RTMGRP_IPV4_ROUTE,
            true,
        )
    }

    /// The kernel's uevent socket (battery, controllers' batteries,
    /// backlight).
    pub fn uevent_socket() -> io::Result<OwnedFd> {
        sys::netlink_socket(Netlink::KobjectUevent, UEVENT_KERNEL_GROUP, true)
    }

    /// Reads every pending datagram; [`Seen::Changed`] when `matters` held
    /// for one (or one was lost).
    pub fn drain(fd: BorrowedFd<'_>, matters: fn(&[u8]) -> bool) -> Seen {
        drain_with(fd, |datagram| datagram.is_none_or(matters))
    }

    /// [`drain`] with `matters` told of a lost datagram (`None`: dropped by
    /// the kernel, or truncated).
    fn drain_with(fd: BorrowedFd<'_>, mut matters: impl FnMut(Option<&[u8]>) -> bool) -> Seen {
        let mut buf = [0u8; 8192];
        let mut seen = Seen::Nothing;
        loop {
            let flags = RecvFlags::DONTWAIT | RecvFlags::TRUNC;
            let n = match rustix::net::recv(fd, &mut buf, flags) {
                Ok((_, n)) => n,
                Err(Errno::AGAIN) => return seen,
                Err(Errno::INTR) => continue,
                // messages were dropped: the state may have changed
                Err(Errno::NOBUFS) => {
                    if matters(None) {
                        seen = Seen::Changed;
                    }
                    continue;
                }
                Err(e) => {
                    log::error!("netlink: {}", io::Error::from(e));
                    return Seen::Failed;
                }
            };
            let datagram = (n <= buf.len()).then(|| &buf[..n]);
            if matters(datagram) {
                seen = Seen::Changed;
            }
        }
    }

    /// The network socket's filter.
    pub fn route_filter(fd: BorrowedFd<'_>) -> Seen {
        drain(fd, route_messages_matter)
    }

    /// A `power_supply` device changed ([`take_uevent_kinds`]).
    pub const POWER_SUPPLY: u8 = 1;
    /// A `backlight` device changed (the kernel reports each brightness set
    /// through sysfs or a hotkey).
    pub const BACKLIGHT: u8 = 2;

    /// The kinds of uevents [`uevent_filter`] saw and the overlays have not
    /// taken yet (the filter may run on the wait helper thread).
    static UEVENT_KINDS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

    /// Notes `kinds` for [`take_uevent_kinds`] (the filter, and the tests'
    /// fake reports).
    pub fn note_uevent_kinds(kinds: u8) {
        UEVENT_KINDS.fetch_or(kinds, std::sync::atomic::Ordering::AcqRel);
    }

    /// The kinds of uevents seen since the last call.
    #[must_use]
    pub fn take_uevent_kinds() -> u8 {
        UEVENT_KINDS.swap(0, std::sync::atomic::Ordering::AcqRel)
    }

    /// The kinds of a uevent datagram ([`POWER_SUPPLY`], [`BACKLIGHT`]); a
    /// lost one may have been either.
    #[must_use]
    pub fn uevent_kinds(datagram: Option<&[u8]>) -> u8 {
        match datagram {
            None => POWER_SUPPLY | BACKLIGHT,
            Some(b) if is_power_supply_uevent(b) => POWER_SUPPLY,
            Some(b) if is_backlight_uevent(b) => BACKLIGHT,
            Some(_) => 0,
        }
    }

    /// The uevent socket's filter, shared by the battery indicator, the
    /// controllers' batteries and the brightness box: each datagram is read
    /// once, its kind noted for [`take_uevent_kinds`].
    pub fn uevent_filter(fd: BorrowedFd<'_>) -> Seen {
        drain_with(fd, |datagram| {
            let kinds = uevent_kinds(datagram);
            note_uevent_kinds(kinds);
            kinds != 0
        })
    }

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_ne_bytes([b[at], b[at + 1]])
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Whether a `NETLINK_ROUTE` datagram may change the default route.
    pub fn route_messages_matter(mut b: &[u8]) -> bool {
        while b.len() >= NLMSG_HDRLEN {
            let len = u32_at(b, 0) as usize;
            if len < NLMSG_HDRLEN || len > b.len() {
                // malformed: look anyway
                return true;
            }
            let payload = &b[NLMSG_HDRLEN..len];
            let matters = match u16_at(b, 4) {
                // rtmsg: family, dst_len...: a default route has no
                // destination
                RTM_NEWROUTE | RTM_DELROUTE => payload.len() < 2 || payload[1] == 0,
                RTM_NEWADDR | RTM_DELADDR | RTM_DELLINK | NLMSG_OVERRUN => true,
                RTM_NEWLINK => {
                    payload.len() < IFINFOMSG_LEN
                        || !has_attribute(&payload[IFINFOMSG_LEN..], IFLA_WIRELESS)
                }
                _ => false,
            };
            if matters {
                return true;
            }
            b = &b[len.next_multiple_of(4).min(b.len())..];
        }
        false
    }

    /// Whether netlink attributes include one of type `kind`.
    fn has_attribute(mut b: &[u8], kind: u16) -> bool {
        while b.len() >= 4 {
            let len = usize::from(u16_at(b, 0));
            if len < 4 {
                return false;
            }
            if u16_at(b, 2) & NLA_TYPE_MASK == kind {
                return true;
            }
            b = &b[len.next_multiple_of(4).min(b.len())..];
        }
        false
    }

    /// Whether a kernel uevent (`ACTION@DEVPATH\0KEY=value\0...`) is a
    /// `power_supply` device's.
    pub fn is_power_supply_uevent(b: &[u8]) -> bool {
        let header = &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())];
        header.windows(14).any(|w| w == b"/power_supply/")
    }

    /// Whether a uevent is about a `backlight` device.
    #[must_use]
    pub fn is_backlight_uevent(b: &[u8]) -> bool {
        let header = &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())];
        header.windows(11).any(|w| w == b"/backlight/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_from_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(read_battery(root.to_str().unwrap()), BatteryInfo::default());
        std::fs::create_dir(root.join("AC")).unwrap();
        std::fs::write(root.join("AC/type"), "Mains\n").unwrap();
        std::fs::create_dir(root.join("BAT0")).unwrap();
        std::fs::write(root.join("BAT0/type"), "Battery\n").unwrap();
        std::fs::write(root.join("BAT0/capacity"), "57\n").unwrap();
        std::fs::write(root.join("BAT0/status"), "Charging\n").unwrap();
        assert_eq!(
            read_battery(root.to_str().unwrap()),
            BatteryInfo {
                has_battery: true,
                level: 57,
                is_charging: true
            }
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn netlink_messages_that_change_the_indicators() {
        use super::events::*;
        let msg = |ty: u16, payload: &[u8]| {
            let len = 16 + payload.len();
            let mut b = Vec::new();
            b.extend_from_slice(&(len as u32).to_ne_bytes());
            b.extend_from_slice(&ty.to_ne_bytes());
            b.extend_from_slice(&[0; 10]);
            b.extend_from_slice(payload);
            b.resize(len.next_multiple_of(4), 0);
            b
        };
        // rtmsg: family, dst_len, src_len, tos, table, protocol, scope, type, flags
        let route = |dst_len: u8| [2, dst_len, 0, 0, 254, 3, 0, 1, 0, 0, 0, 0];
        assert!(route_messages_matter(&msg(24, &route(0))));
        assert!(route_messages_matter(&msg(25, &route(0))));
        assert!(!route_messages_matter(&msg(24, &route(24))));
        assert!(route_messages_matter(&msg(20, &[2, 24, 0, 0, 0, 0, 0, 0])));
        // a link change, but not a wireless extension event
        let link = |attr: u16| {
            let mut p = vec![0u8; 16];
            p.extend_from_slice(&8u16.to_ne_bytes());
            p.extend_from_slice(&attr.to_ne_bytes());
            p.extend_from_slice(&[0; 4]);
            p
        };
        assert!(route_messages_matter(&msg(16, &link(3))));
        assert!(!route_messages_matter(&msg(16, &link(11))));
        // several messages in one datagram
        assert!(route_messages_matter(
            &[msg(16, &link(11)), msg(25, &route(0))].concat()
        ));
        assert!(!route_messages_matter(
            &[msg(16, &link(11)), msg(24, &route(16))].concat()
        ));

        assert!(is_power_supply_uevent(
            b"change@/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0\0ACTION=change\0"
        ));
        assert!(!is_power_supply_uevent(
            b"add@/devices/platform/usb1/1-1\0SUBSYSTEM=usb\0/power_supply/\0"
        ));
        assert!(!is_backlight_uevent(
            b"change@/devices/pci0000:00/0000:00:02.0/drm/card0/card0-eDP-1/intel_backlight\0"
        ));
        assert!(is_backlight_uevent(
            b"change@/devices/platform/backlight/backlight/backlight\0ACTION=change\0"
        ));
        assert!(is_backlight_uevent(
            b"change@/devices/pci0000:00/0000:00:02.0/backlight/intel_backlight\0SOURCE=sysfs\0"
        ));
    }

    #[test]
    fn uevent_kinds_of_each_datagram() {
        use super::events::*;
        assert_eq!(
            uevent_kinds(Some(
                b"change@/devices/x/power_supply/BAT0\0ACTION=change\0"
            )),
            POWER_SUPPLY
        );
        assert_eq!(
            uevent_kinds(Some(b"change@/devices/x/backlight/intel_backlight\0")),
            BACKLIGHT
        );
        assert_eq!(uevent_kinds(Some(b"add@/devices/platform/usb1/1-1\0")), 0);
        // a lost datagram may have been either
        assert_eq!(uevent_kinds(None), POWER_SUPPLY | BACKLIGHT);
    }

    #[test]
    fn the_first_backlight_and_its_level() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.to_str().unwrap();
        assert_eq!(first_backlight(path), None);
        assert_eq!(first_backlight("/nonexistent"), None);
        for (name, max, value) in [("b", "255", "128"), ("a", "0", "5"), ("c", "10", "3")] {
            std::fs::create_dir(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("max_brightness"), max).unwrap();
            std::fs::write(root.join(name).join("brightness"), value).unwrap();
        }
        // upstream 7f5010e5: the first one in name order with a maximum
        let (file, max) = first_backlight(path).unwrap();
        assert_eq!((file.clone(), max), (root.join("b/brightness"), 255));
        assert_eq!(backlight_level(&file, max), 50);
        std::fs::write(&file, "255\n").unwrap();
        assert_eq!(backlight_level(&file, max), 100);
        // off (suspend) or unreadable: nothing to show
        std::fs::write(&file, "0").unwrap();
        assert_eq!(backlight_level(&file, max), -1);
        assert_eq!(backlight_level(&root.join("none"), max), -1);
    }

    /// The sockets open and stay quiet when nothing changes (skipped where
    /// netlink is not available, the indicators then read on the minute).
    #[cfg(target_os = "linux")]
    #[test]
    fn netlink_sockets_open_without_events() {
        use super::events::*;
        use crate::core::wait_fds::Seen;
        use std::os::fd::AsFd;
        if let Ok(fd) = route_socket() {
            assert_ne!(route_filter(fd.as_fd()), Seen::Failed);
        }
        if let Ok(fd) = uevent_socket() {
            assert_ne!(uevent_filter(fd.as_fd()), Seen::Failed);
        }
    }

    #[test]
    fn the_ip_address_is_ipv4_first_on_running_links() {
        use crate::core::sys::ifaddrs::IfAddr;
        const UP: u32 = (libc::IFF_UP | libc::IFF_RUNNING).cast_unsigned();
        const LOOP: u32 = UP | libc::IFF_LOOPBACK.cast_unsigned();
        let a = |name: &str, flags: u32, addr: &str| IfAddr {
            name: name.to_owned(),
            flags,
            addr: addr.parse().unwrap(),
            prefix: 24,
        };
        let pick = |list: &[IfAddr]| pick_ip_address(list).map(|a| a.to_string());
        // upstream 44d7861a
        assert_eq!(pick(&[]), None);
        assert_eq!(
            pick(&[a("lo", LOOP, "127.0.0.1"), a("lo", LOOP, "::1")]),
            None
        );
        // a link that is down, or up without carrier, does not count
        assert_eq!(
            pick(&[a("eth0", libc::IFF_UP.cast_unsigned(), "192.168.1.2")]),
            None
        );
        // IPv4 before IPv6, whatever the order or the link's name
        assert_eq!(
            pick(&[a("eth0", UP, "2001:db8::1"), a("br0", UP, "10.0.0.5")]).as_deref(),
            Some("10.0.0.5")
        );
        // a configured address before a link-local one, which is kept
        // when it is the only one
        assert_eq!(
            pick(&[a("eth0", UP, "169.254.3.4"), a("wlan0", UP, "192.168.1.2")]).as_deref(),
            Some("192.168.1.2")
        );
        assert_eq!(
            pick(&[a("eth0", UP, "169.254.3.4"), a("wlan0", UP, "2001:db8::1")]).as_deref(),
            Some("169.254.3.4")
        );
        for bad in ["0.0.0.0", "255.255.255.255", "127.0.1.1", "224.0.0.1"] {
            assert_eq!(pick(&[a("eth0", UP, bad)]), None, "{bad}");
        }
        for bad in ["::", "fe80::1", "ff02::1"] {
            assert_eq!(pick(&[a("eth0", UP, bad)]), None, "{bad}");
        }
        assert_eq!(
            pick(&[a("eth0", UP, "fe80::1"), a("eth0", UP, "2001:db8::1")]).as_deref(),
            Some("2001:db8::1")
        );
        // the machine's own addresses read (whatever the answer)
        let _ = ip_address_connected();
        assert_eq!(ip_address_now(), ip_address());
    }

    #[test]
    fn default_route() {
        let header = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n";
        assert!(!has_default_route(header));
        assert!(has_default_route(&format!(
            "{header}eth0\t00000000\t0101A8C0\t0003\t0\t0\t0\t00000000\n"
        )));
        assert!(!has_default_route(&format!(
            "{header}eth0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n"
        )));
    }
}
