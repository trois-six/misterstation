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

/// Whether `addr` reaches past this machine: not loopback, not IPv6
/// link-local.
fn usable_address(addr: std::net::IpAddr) -> bool {
    match addr {
        std::net::IpAddr::V4(a) => !a.is_loopback() && !a.is_unspecified(),
        std::net::IpAddr::V6(a) => {
            !a.is_loopback() && !a.is_unspecified() && (a.segments()[0] & 0xffc0) != 0xfe80
        }
    }
}

/// Whether an interface name is a network link (`queryIPAddress`'s
/// filter: Ethernet, Wi-Fi, USB or peer-to-peer links).
fn is_link_name(name: &str) -> bool {
    ["eth", "wlan", "mlan", "en", "wl", "p2p", "usb"]
        .iter()
        .any(|n| name.contains(n))
}

/// Batocera's `ApiSystem::getIpAddress() != "NOT CONNECTED"`, the check of
/// the actions that need a network (the theme installer's `checkNetwork`,
/// the system view's `cheevos` action): a network link has an IPv4 or
/// non-link-local IPv6 address (`getifaddrs`: one netlink request, no
/// file). Read when the action runs, not cached. True when the addresses
/// can't be read (the action's own download then tells).
pub fn ip_address_connected() -> bool {
    match link_addresses() {
        Some(addresses) => addresses.into_iter().any(usable_address),
        // unknown: let the download tell
        None => true,
    }
}

/// Batocera's `Platform::queryIPAddress`: the first IPv4 address of a
/// network link, else its first IPv6 address that is not link-local;
/// `None` without one (or when the addresses can't be read).
pub fn query_ip_address() -> Option<String> {
    let addresses = link_addresses()?;
    addresses
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| {
            addresses.iter().find(
                |a| matches!(a, std::net::IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) != 0xfe80),
            )
        })
        .map(ToString::to_string)
}

/// The IPv4 and IPv6 addresses of the network links (`getifaddrs`, in its
/// order); `None` when they can't be read.
fn link_addresses() -> Option<Vec<std::net::IpAddr>> {
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: ifap is a valid out pointer; the list is freed below.
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
        return None;
    }
    let mut addresses = Vec::new();
    let mut cur = ifap;
    while !cur.is_null() {
        // SAFETY: cur is a node of the list getifaddrs returned.
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: ifa_name is a C string of the list.
        let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) };
        if !is_link_name(&name.to_string_lossy()) {
            continue;
        }
        // SAFETY: ifa_addr points to a sockaddr of the family it says.
        let addr = unsafe {
            match i32::from((*ifa.ifa_addr).sa_family) {
                libc::AF_INET => {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(
                        u32::from_be(sin.sin_addr.s_addr),
                    )))
                }
                libc::AF_INET6 => {
                    let sin6 = &*(ifa.ifa_addr as *const libc::sockaddr_in6);
                    Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(
                        sin6.sin6_addr.s6_addr,
                    )))
                }
                _ => None,
            }
        };
        addresses.extend(addr);
    }
    // SAFETY: ifap came from getifaddrs.
    unsafe { libc::freeifaddrs(ifap) };
    Some(addresses)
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
    use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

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

    fn netlink_socket(protocol: libc::c_int, groups: u32) -> io::Result<OwnedFd> {
        // SAFETY: plain syscall; the result is checked.
        let fd = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                protocol,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a fresh descriptor nothing else owns.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: all-zero is a valid sockaddr_nl.
        let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_groups = groups;
        // SAFETY: a valid address of the given size.
        let r = unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&raw const addr).cast(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }

    /// The network changes socket.
    pub fn route_socket() -> io::Result<OwnedFd> {
        netlink_socket(
            libc::NETLINK_ROUTE,
            RTMGRP_LINK | RTMGRP_IPV4_IFADDR | RTMGRP_IPV4_ROUTE,
        )
    }

    /// The battery changes socket.
    pub fn uevent_socket() -> io::Result<OwnedFd> {
        netlink_socket(libc::NETLINK_KOBJECT_UEVENT, UEVENT_KERNEL_GROUP)
    }

    /// Reads every pending datagram; [`Seen::Changed`] when `matters` held
    /// for one (or one was lost).
    fn drain(fd: BorrowedFd<'_>, matters: fn(&[u8]) -> bool) -> Seen {
        let mut buf = [0u8; 8192];
        let mut seen = Seen::Nothing;
        loop {
            // SAFETY: receives into a valid buffer of its size.
            let n = unsafe {
                libc::recv(
                    fd.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    libc::MSG_DONTWAIT | libc::MSG_TRUNC,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(libc::EAGAIN) => return seen,
                    Some(libc::EINTR) => continue,
                    // messages were dropped: the state may have changed
                    Some(libc::ENOBUFS) => seen = Seen::Changed,
                    _ => {
                        log::error!("netlink: {e}");
                        return Seen::Failed;
                    }
                }
                continue;
            }
            let n = n as usize;
            if n > buf.len() || matters(&buf[..n]) {
                seen = Seen::Changed;
            }
        }
    }

    /// The network socket's filter.
    pub fn route_filter(fd: BorrowedFd<'_>) -> Seen {
        drain(fd, route_messages_matter)
    }

    /// The battery socket's filter.
    pub fn uevent_filter(fd: BorrowedFd<'_>) -> Seen {
        drain(fd, is_power_supply_uevent)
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
    fn only_addresses_beyond_this_machine_count() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        assert!(usable_address(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 2))));
        assert!(!usable_address(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!usable_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));
        assert!(!usable_address(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!usable_address(IpAddr::V6("fe80::1".parse().unwrap())));
        assert!(usable_address(IpAddr::V6("2001:db8::1".parse().unwrap())));
        for link in ["eth0", "wlan0", "enp3s0", "wlp2s0", "usb0", "p2p0"] {
            assert!(is_link_name(link), "{link}");
        }
        for other in ["lo", "docker0", "tun0", "virbr0"] {
            assert!(!is_link_name(other), "{other}");
        }
        // the machine's own addresses read (whatever the answer)
        let _ = ip_address_connected();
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
