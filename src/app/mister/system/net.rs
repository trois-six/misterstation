//! Network status of MiSTer Linux, and change events.
//!
//! * [`snapshot`]: interfaces (`/sys/class/net`: kind, MAC, operational
//!   state, carrier, speed), IPv4 addresses (`getifaddrs`), the default
//!   gateway (`/proc/net/route`), DNS servers (`/etc/resolv.conf`, written
//!   by dhcpcd) and the hostname. A handful of procfs/sysfs reads (RAM)
//!   and one `getifaddrs`: well under a millisecond.
//! * [`NetlinkSocket`]: an rtnetlink socket subscribed to link, IPv4
//!   address and IPv4 route changes, parsed into [`NetEvent`]s. DHCP leases
//!   show up as `RTM_NEWADDR` (dhcpcd has no event channel of its own).
//! * [`NetMonitor`]: what a network menu opens: a [`Worker`] that posts a
//!   first snapshot, then sleeps on the netlink socket and posts a new
//!   snapshot after each burst of changes. Dropping it closes the socket
//!   and joins the thread.
//!
//! Main_MiSTer's menu shows the IPv4 of `eth0` or of a `wlan*` interface
//! (`getNet` in `menu.cpp`); [`NetStatus::main_ip`] reproduces its choice.
//!
//! Cost: nothing until a menu calls these. While a network menu is open:
//! one thread (64 KiB stack), one netlink socket with an 8 KiB receive
//! buffer, no timer; a new snapshot only when the kernel reports a change.

use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::Path;

use super::worker::{Ready, Source, Waker, Worker};
use super::{Roots, read_line, read_small};

/// What an interface is, from sysfs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Loopback,
    Ethernet,
    Wireless,
    Other,
}

/// An IPv4 address with its prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4Net {
    pub addr: Ipv4Addr,
    pub prefix: u8,
}

/// One network interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    /// `ifindex`.
    pub index: u32,
    pub kind: LinkKind,
    /// `address` (`"02:03:04:05:06:07"`).
    pub mac: Option<String>,
    /// `operstate` (`"up"`, `"down"`, `"dormant"`, `"unknown"`...).
    pub operstate: Option<String>,
    /// `carrier`; `None` while the interface is down (the kernel refuses
    /// the read).
    pub carrier: Option<bool>,
    /// `speed` in Mb/s; `None` when unknown (down, Wi-Fi).
    pub speed_mbps: Option<u32>,
    /// IPv4 addresses, in `getifaddrs` order.
    pub ipv4: Vec<Ipv4Net>,
}

impl Interface {
    /// Whether the link is up with a carrier (`operstate` `up`, or
    /// `unknown` with a carrier, as for some USB adapters).
    pub fn is_connected(&self) -> bool {
        match self.operstate.as_deref() {
            Some("up") => true,
            Some("unknown") => self.carrier == Some(true),
            _ => false,
        }
    }
}

/// The network as a system menu shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetStatus {
    pub hostname: Option<String>,
    /// Sorted by `ifindex`.
    pub interfaces: Vec<Interface>,
    /// Default IPv4 route with the lowest metric: interface and gateway.
    pub gateway: Option<(String, Ipv4Addr)>,
    /// `nameserver` lines of `/etc/resolv.conf`.
    pub dns: Vec<IpAddr>,
}

/// Which link Main's menu reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainNet {
    /// `eth0` (Main's `netType` 1).
    Ethernet,
    /// A `wlan*` interface (`netType` 2).
    Wireless,
}

impl NetStatus {
    /// Main's `getNet(0)`/`getNet(spec)`: the last IPv4 address of `eth0`,
    /// overridden by the last one of a `wlan*` interface, ignoring
    /// link-local `169.254.x.x` addresses.
    pub fn main_ip(&self) -> Option<(MainNet, Ipv4Addr)> {
        let mut eth = None;
        let mut wlan = None;
        for iface in &self.interfaces {
            for a in &iface.ipv4 {
                if a.addr.octets()[..2] == [169, 254] {
                    continue;
                }
                if iface.name == "eth0" {
                    eth = Some(a.addr);
                }
                if iface.name.starts_with("wlan") {
                    wlan = Some(a.addr);
                }
            }
        }
        wlan.map(|a| (MainNet::Wireless, a))
            .or(eth.map(|a| (MainNet::Ethernet, a)))
    }

    /// The interface named `name`.
    pub fn interface(&self, name: &str) -> Option<&Interface> {
        self.interfaces.iter().find(|i| i.name == name)
    }
}

/// An IPv4 address of an interface, as `getifaddrs` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfAddr {
    pub name: String,
    pub net: Ipv4Net,
}

/// The IPv4 addresses of all interfaces (`getifaddrs`, `AF_INET` only).
pub fn ipv4_addresses() -> io::Result<Vec<IfAddr>> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` receives a list freed below with freeifaddrs.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut out = Vec::new();
    let mut cur = head;
    // SAFETY: walks the list getifaddrs returned; every pointer is checked
    // for NULL and AF_INET addresses are sockaddr_in.
    unsafe {
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_addr.is_null()
                && i32::from((*ifa.ifa_addr).sa_family) == libc::AF_INET
                && !ifa.ifa_name.is_null()
            {
                let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                let addr = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                let prefix = if ifa.ifa_netmask.is_null() {
                    32
                } else {
                    let mask = &*(ifa.ifa_netmask as *const libc::sockaddr_in);
                    u32::from_be(mask.sin_addr.s_addr).count_ones() as u8
                };
                let name = std::ffi::CStr::from_ptr(ifa.ifa_name)
                    .to_string_lossy()
                    .into_owned();
                out.push(IfAddr {
                    name,
                    net: Ipv4Net { addr, prefix },
                });
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(head);
    }
    Ok(out)
}

/// `ARPHRD_ETHER` and `ARPHRD_LOOPBACK` (`/sys/class/net/<if>/type`).
const ARPHRD_ETHER: u32 = 1;
const ARPHRD_LOOPBACK: u32 = 772;

/// Reads one interface's sysfs directory (`/sys/class/net/<name>`).
fn read_interface(dir: &Path, name: &str) -> Interface {
    let attr = |a: &str| read_line(&dir.join(a)).map(|s| s.trim().to_owned());
    let ty = attr("type").and_then(|s| s.parse::<u32>().ok());
    let kind = if ty == Some(ARPHRD_LOOPBACK) || name == "lo" {
        LinkKind::Loopback
    } else if dir.join("wireless").is_dir() || dir.join("phy80211").exists() {
        LinkKind::Wireless
    } else if ty == Some(ARPHRD_ETHER) {
        LinkKind::Ethernet
    } else {
        LinkKind::Other
    };
    Interface {
        name: name.to_owned(),
        index: attr("ifindex").and_then(|s| s.parse().ok()).unwrap_or(0),
        kind,
        mac: attr("address").filter(|s| !s.is_empty()),
        operstate: attr("operstate"),
        carrier: attr("carrier").and_then(|s| match s.as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        }),
        speed_mbps: attr("speed")
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|&s| s > 0)
            .map(|s| s as u32),
        ipv4: Vec::new(),
    }
}

/// The default IPv4 route with the lowest metric in `/proc/net/route`
/// (`RTF_UP | RTF_GATEWAY`, destination and mask 0). Addresses are printed
/// as the native-endian integer of the network-order bytes.
pub fn parse_default_route(route: &str) -> Option<(String, Ipv4Addr)> {
    const RTF_UP: u32 = 0x1;
    const RTF_GATEWAY: u32 = 0x2;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    let mut best: Option<(u32, String, Ipv4Addr)> = None;
    for line in route.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 8 {
            continue;
        }
        let (Some(dst), Some(gw), Some(flags), Some(mask)) =
            (hex(f[1]), hex(f[2]), hex(f[3]), hex(f[7]))
        else {
            continue;
        };
        let metric = f[6].parse::<u32>().unwrap_or(u32::MAX);
        if dst != 0 || mask != 0 || flags & (RTF_UP | RTF_GATEWAY) != RTF_UP | RTF_GATEWAY {
            continue;
        }
        if best.as_ref().is_none_or(|(m, _, _)| metric < *m) {
            best = Some((metric, f[0].to_owned(), Ipv4Addr::from(gw.to_ne_bytes())));
        }
    }
    best.map(|(_, iface, gw)| (iface, gw))
}

/// The `nameserver` addresses of a `resolv.conf`.
pub fn parse_resolv_conf(text: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            (words.next() == Some("nameserver"))
                .then(|| words.next()?.parse().ok())
                .flatten()
        })
        .collect()
}

/// The network status, with the addresses `getifaddrs` gives now.
pub fn snapshot(roots: &Roots) -> NetStatus {
    let addrs = ipv4_addresses().unwrap_or_else(|e| {
        log::warn!("MiSTer: getifaddrs failed: {e}");
        Vec::new()
    });
    snapshot_with(roots, &addrs)
}

/// The network status with the given addresses (tests use fake ones).
pub fn snapshot_with(roots: &Roots, addrs: &[IfAddr]) -> NetStatus {
    let class = roots.sys.join("class/net");
    let mut interfaces: Vec<Interface> = std::fs::read_dir(&class)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    read_interface(&class.join(&name), &name)
                })
                .collect()
        })
        .unwrap_or_default();
    interfaces.sort_by(|a, b| a.index.cmp(&b.index).then_with(|| a.name.cmp(&b.name)));
    for a in addrs {
        if let Some(iface) = interfaces.iter_mut().find(|i| i.name == a.name) {
            iface.ipv4.push(a.net);
        }
    }
    NetStatus {
        hostname: read_line(&roots.proc_dir.join("sys/kernel/hostname")),
        interfaces,
        gateway: read_small(&roots.proc_dir.join("net/route"))
            .and_then(|r| parse_default_route(&r)),
        dns: read_small(&roots.root.join("etc/resolv.conf"))
            .map(|r| parse_resolv_conf(&r))
            .unwrap_or_default(),
    }
}

/// A change reported by rtnetlink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetEvent {
    /// `RTM_NEWLINK`/`RTM_DELLINK`.
    Link {
        index: u32,
        name: Option<String>,
        /// `IFF_UP`.
        up: bool,
        /// `IFF_LOWER_UP` (carrier).
        lower_up: bool,
        removed: bool,
    },
    /// `RTM_NEWADDR`/`RTM_DELADDR` (IPv4).
    Address {
        index: u32,
        net: Option<Ipv4Net>,
        removed: bool,
    },
    /// `RTM_NEWROUTE`/`RTM_DELROUTE` (IPv4); `default` for a 0/0 route.
    Route { default: bool, removed: bool },
    /// The socket's buffer overflowed (`ENOBUFS`): events were lost, the
    /// state must be read again.
    Overrun,
}

/// rtnetlink constants (`<linux/rtnetlink.h>`, `<linux/netlink.h>`).
mod rt {
    pub const NLMSG_HDRLEN: usize = 16;
    pub const NLMSG_ERROR: u16 = 2;
    pub const NLMSG_DONE: u16 = 3;
    pub const RTM_NEWLINK: u16 = 16;
    pub const RTM_DELLINK: u16 = 17;
    pub const RTM_NEWADDR: u16 = 20;
    pub const RTM_DELADDR: u16 = 21;
    pub const RTM_NEWROUTE: u16 = 24;
    pub const RTM_DELROUTE: u16 = 25;
    pub const IFINFOMSG_LEN: usize = 16;
    pub const IFADDRMSG_LEN: usize = 8;
    pub const RTMSG_LEN: usize = 12;
    pub const IFLA_IFNAME: u16 = 3;
    pub const IFA_ADDRESS: u16 = 1;
    pub const IFA_LOCAL: u16 = 2;
    pub const IFF_UP: u32 = 0x1;
    pub const IFF_LOWER_UP: u32 = 0x1_0000;
    pub const RTMGRP_LINK: u32 = 0x1;
    pub const RTMGRP_IPV4_IFADDR: u32 = 0x10;
    pub const RTMGRP_IPV4_ROUTE: u32 = 0x40;
    pub const AF_INET: u8 = 2;
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The `rtattr`s after a fixed header: `(type, payload)`.
fn attributes(body: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let len = usize::from(u16_at(body, at)?);
        let ty = u16_at(body, at + 2)?;
        if len < 4 || at + len > body.len() {
            return None;
        }
        let payload = &body[at + 4..at + len];
        at += align4(len);
        Some((ty & 0x3FFF, payload))
    })
}

/// Parses a datagram of rtnetlink messages into `out`. Malformed or
/// truncated messages end the parse; unknown ones are skipped.
pub fn parse_messages(buf: &[u8], out: &mut Vec<NetEvent>) {
    let mut at = 0;
    while at + rt::NLMSG_HDRLEN <= buf.len() {
        let (Some(len), Some(ty)) = (u32_at(buf, at), u16_at(buf, at + 4)) else {
            return;
        };
        let len = len as usize;
        if len < rt::NLMSG_HDRLEN || at + len > buf.len() {
            return;
        }
        let msg = &buf[at + rt::NLMSG_HDRLEN..at + len];
        match ty {
            rt::NLMSG_DONE | rt::NLMSG_ERROR => {}
            rt::RTM_NEWLINK | rt::RTM_DELLINK if msg.len() >= rt::IFINFOMSG_LEN => {
                let index = u32_at(msg, 4).unwrap_or(0);
                let flags = u32_at(msg, 8).unwrap_or(0);
                let name = attributes(&msg[rt::IFINFOMSG_LEN..])
                    .find(|(t, _)| *t == rt::IFLA_IFNAME)
                    .map(|(_, p)| {
                        let end = p.iter().position(|&c| c == 0).unwrap_or(p.len());
                        String::from_utf8_lossy(&p[..end]).into_owned()
                    });
                out.push(NetEvent::Link {
                    index,
                    name,
                    up: flags & rt::IFF_UP != 0,
                    lower_up: flags & rt::IFF_LOWER_UP != 0,
                    removed: ty == rt::RTM_DELLINK,
                });
            }
            rt::RTM_NEWADDR | rt::RTM_DELADDR
                if msg.len() >= rt::IFADDRMSG_LEN && msg[0] == rt::AF_INET =>
            {
                let prefix = msg[1];
                let index = u32_at(msg, 4).unwrap_or(0);
                let mut local = None;
                let mut address = None;
                for (t, p) in attributes(&msg[rt::IFADDRMSG_LEN..]) {
                    if let Ok(b) = <[u8; 4]>::try_from(p) {
                        match t {
                            rt::IFA_LOCAL => local = Some(Ipv4Addr::from(b)),
                            rt::IFA_ADDRESS => address = Some(Ipv4Addr::from(b)),
                            _ => {}
                        }
                    }
                }
                out.push(NetEvent::Address {
                    index,
                    net: local.or(address).map(|addr| Ipv4Net { addr, prefix }),
                    removed: ty == rt::RTM_DELADDR,
                });
            }
            rt::RTM_NEWROUTE | rt::RTM_DELROUTE
                if msg.len() >= rt::RTMSG_LEN && msg[0] == rt::AF_INET =>
            {
                out.push(NetEvent::Route {
                    default: msg[1] == 0,
                    removed: ty == rt::RTM_DELROUTE,
                });
            }
            _ => {}
        }
        at += align4(len);
    }
}

/// Size of the receive buffer (the kernel's own messages are below 4 KiB).
const RECV_BUFFER: usize = 8 * 1024;

/// An rtnetlink socket subscribed to link, IPv4 address and IPv4 route
/// changes. Non-blocking; wait for it with [`Source::readable`].
pub struct NetlinkSocket {
    fd: OwnedFd,
    buf: Vec<u8>,
}

impl NetlinkSocket {
    /// Opens and binds the socket (no privilege needed).
    pub fn open() -> io::Result<Self> {
        // SAFETY: plain system call; the result is checked.
        let fd = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
                libc::NETLINK_ROUTE,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is a new descriptor owned by nobody else.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: an all-zero sockaddr_nl is valid; the fields are set below.
        let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_groups = rt::RTMGRP_LINK | rt::RTMGRP_IPV4_IFADDR | rt::RTMGRP_IPV4_ROUTE;
        // SAFETY: binds to a valid sockaddr_nl of the given size.
        let r = unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&addr as *const libc::sockaddr_nl).cast(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd,
            buf: vec![0; RECV_BUFFER],
        })
    }

    /// Reads every pending datagram, appending their events to `out`.
    pub fn read_events(&mut self, out: &mut Vec<NetEvent>) -> io::Result<()> {
        loop {
            // SAFETY: receives into the owned buffer, within its length.
            let n = unsafe {
                libc::recv(
                    self.fd.as_raw_fd(),
                    self.buf.as_mut_ptr().cast(),
                    self.buf.len(),
                    0,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(libc::EAGAIN) => return Ok(()),
                    Some(libc::EINTR) => continue,
                    Some(libc::ENOBUFS) => {
                        out.push(NetEvent::Overrun);
                        continue;
                    }
                    _ => return Err(e),
                }
            }
            if n == 0 {
                return Ok(());
            }
            parse_messages(&self.buf[..n as usize], out);
        }
    }
}

impl AsFd for NetlinkSocket {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// The network status of an open network menu, kept current from netlink
/// events on a [`Worker`]. See the module documentation.
pub struct NetMonitor {
    worker: Worker<NetStatus>,
}

impl NetMonitor {
    /// Subscribes to changes, then starts the worker, which posts a first
    /// snapshot right away. `waker` is called after each post.
    pub fn start(roots: Roots, waker: Option<Waker>) -> io::Result<Self> {
        // subscribe before the first snapshot so no change is missed
        let mut socket = NetlinkSocket::open()?;
        let worker = Worker::spawn("net", waker, move |ctx| {
            ctx.post(snapshot(&roots));
            let mut events = Vec::new();
            loop {
                match ctx.wait(&[Source::readable(socket.as_fd())]) {
                    Ok(Ready::Stop) => return,
                    Ok(_) => {}
                    Err(e) => {
                        log::error!("MiSTer: network monitor stopped: {e}");
                        return;
                    }
                }
                events.clear();
                if let Err(e) = socket.read_events(&mut events) {
                    log::error!("MiSTer: netlink read failed: {e}");
                    return;
                }
                if !events.is_empty() {
                    ctx.post(snapshot(&roots));
                }
            }
        })?;
        Ok(Self { worker })
    }

    /// The latest status posted since the last call.
    pub fn take(&self) -> Option<NetStatus> {
        self.worker.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A DE10-Nano with its on-board Ethernet and a Wi-Fi dongle.
    fn fake_mister(base: &Path) -> Roots {
        let r = Roots::under(base);
        let iface = |name: &str, attrs: &[(&str, &str)]| {
            let d = r.sys.join("class/net").join(name);
            fs::create_dir_all(&d).unwrap();
            for (k, v) in attrs {
                fs::write(d.join(k), format!("{v}\n")).unwrap();
            }
        };
        iface(
            "lo",
            &[
                ("ifindex", "1"),
                ("type", "772"),
                ("address", "00:00:00:00:00:00"),
                ("operstate", "unknown"),
                ("carrier", "1"),
            ],
        );
        iface(
            "eth0",
            &[
                ("ifindex", "2"),
                ("type", "1"),
                ("address", "02:03:04:05:06:07"),
                ("operstate", "up"),
                ("carrier", "1"),
                ("speed", "1000"),
            ],
        );
        iface(
            "wlan0",
            &[
                ("ifindex", "3"),
                ("type", "1"),
                ("address", "e8:4e:06:aa:bb:cc"),
                ("operstate", "dormant"),
                ("carrier", "0"),
                ("speed", "-1"),
            ],
        );
        fs::create_dir_all(r.sys.join("class/net/wlan0/wireless")).unwrap();
        fs::create_dir_all(r.proc_dir.join("sys/kernel")).unwrap();
        fs::write(r.proc_dir.join("sys/kernel/hostname"), "MiSTer\n").unwrap();
        fs::create_dir_all(r.proc_dir.join("net")).unwrap();
        fs::write(
            r.proc_dir.join("net/route"),
            "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
             wlan0\t00000000\t0101A8C0\t0003\t0\t0\t303\t00000000\t0\t0\t0\n\
             eth0\t00000000\t0102A8C0\t0003\t0\t0\t202\t00000000\t0\t0\t0\n\
             eth0\t0002A8C0\t00000000\t0001\t0\t0\t202\t00FFFFFF\t0\t0\t0\n",
        )
        .unwrap();
        fs::create_dir_all(r.root.join("etc")).unwrap();
        fs::write(
            r.root.join("etc/resolv.conf"),
            "# Generated by dhcpcd from eth0.dhcp\ndomain lan\nnameserver 192.168.2.1\nnameserver fd00::1\nnameserver bogus\n",
        )
        .unwrap();
        r
    }

    fn addr(name: &str, a: [u8; 4], prefix: u8) -> IfAddr {
        IfAddr {
            name: name.into(),
            net: Ipv4Net {
                addr: Ipv4Addr::from(a),
                prefix,
            },
        }
    }

    #[test]
    fn snapshot_of_a_fake_mister() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let s = snapshot_with(
            &r,
            &[
                addr("lo", [127, 0, 0, 1], 8),
                addr("eth0", [192, 168, 2, 42], 24),
            ],
        );
        assert_eq!(s.hostname.as_deref(), Some("MiSTer"));
        let names: Vec<_> = s.interfaces.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["lo", "eth0", "wlan0"]);
        let eth = s.interface("eth0").unwrap();
        assert_eq!(eth.kind, LinkKind::Ethernet);
        assert_eq!(eth.mac.as_deref(), Some("02:03:04:05:06:07"));
        assert_eq!(eth.speed_mbps, Some(1000));
        assert!(eth.is_connected());
        assert_eq!(eth.ipv4[0].prefix, 24);
        let wlan = s.interface("wlan0").unwrap();
        assert_eq!(wlan.kind, LinkKind::Wireless);
        assert_eq!(wlan.speed_mbps, None);
        assert_eq!(wlan.carrier, Some(false));
        assert!(!wlan.is_connected());
        assert_eq!(s.interface("lo").unwrap().kind, LinkKind::Loopback);
        assert!(s.interface("lo").unwrap().is_connected());
        assert_eq!(
            s.gateway,
            Some(("eth0".to_string(), Ipv4Addr::new(192, 168, 2, 1)))
        );
        assert_eq!(
            s.dns,
            [
                "192.168.2.1".parse::<IpAddr>().unwrap(),
                "fd00::1".parse().unwrap()
            ]
        );
        assert_eq!(
            s.main_ip(),
            Some((MainNet::Ethernet, Ipv4Addr::new(192, 168, 2, 42)))
        );
    }

    #[test]
    fn main_prefers_wifi_and_skips_link_local() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let s = snapshot_with(
            &r,
            &[
                addr("eth0", [192, 168, 2, 42], 24),
                addr("wlan0", [10, 0, 0, 5], 24),
                addr("wlan0", [169, 254, 3, 4], 16),
            ],
        );
        assert_eq!(
            s.main_ip(),
            Some((MainNet::Wireless, Ipv4Addr::new(10, 0, 0, 5)))
        );
        let s = snapshot_with(&r, &[addr("eth0", [169, 254, 1, 1], 16)]);
        assert_eq!(s.main_ip(), None);
        // nothing at all on an empty tree
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(
            snapshot_with(&Roots::under(empty.path()), &[]),
            NetStatus::default()
        );
    }

    #[test]
    fn route_and_resolv_parsing() {
        assert_eq!(parse_default_route("header only\n"), None);
        assert_eq!(
            parse_default_route("h\nbad line\neth0\t00000000\t0101A8C0\t0001\t0\t0\t0\t00000000\n"),
            None,
            "a route without RTF_GATEWAY is not a default gateway"
        );
        assert!(parse_resolv_conf("nameserver\nsearch x\n").is_empty());
    }

    /// Builds one netlink message.
    fn msg(ty: u16, fixed: &[u8], attrs: &[(u16, &[u8])]) -> Vec<u8> {
        let mut body = fixed.to_vec();
        for (t, p) in attrs {
            let len = 4 + p.len();
            body.extend_from_slice(&(len as u16).to_ne_bytes());
            body.extend_from_slice(&t.to_ne_bytes());
            body.extend_from_slice(p);
            body.resize(align4(body.len()), 0);
        }
        let mut m = Vec::new();
        m.extend_from_slice(&((16 + body.len()) as u32).to_ne_bytes());
        m.extend_from_slice(&ty.to_ne_bytes());
        m.extend_from_slice(&[0; 10]);
        m.extend_from_slice(&body);
        m
    }

    #[test]
    fn netlink_messages() {
        let mut ifinfo = vec![0u8; 16];
        ifinfo[4..8].copy_from_slice(&3u32.to_ne_bytes());
        ifinfo[8..12].copy_from_slice(&(rt::IFF_UP | rt::IFF_LOWER_UP | 0x40).to_ne_bytes());
        let mut ifaddr = vec![rt::AF_INET, 24, 0, 0];
        ifaddr.extend_from_slice(&3u32.to_ne_bytes());
        let mut ifaddr6 = ifaddr.clone();
        ifaddr6[0] = 10;
        let rtmsg = [rt::AF_INET, 0, 0, 0, 254, 3, 0, 1, 0, 0, 0, 0];

        let mut buf = msg(rt::RTM_NEWLINK, &ifinfo, &[(rt::IFLA_IFNAME, b"wlan0\0")]);
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr,
            &[
                (rt::IFA_ADDRESS, &[10, 0, 0, 5]),
                (rt::IFA_LOCAL, &[10, 0, 0, 5]),
            ],
        ));
        buf.extend(msg(rt::RTM_NEWADDR, &ifaddr6, &[]));
        buf.extend(msg(rt::RTM_DELROUTE, &rtmsg, &[]));
        buf.extend(msg(
            rt::RTM_DELADDR,
            &ifaddr,
            &[(rt::IFA_ADDRESS, &[10, 0, 0, 5])],
        ));
        buf.extend(msg(rt::NLMSG_DONE, &[0; 4], &[]));
        let mut out = Vec::new();
        parse_messages(&buf, &mut out);
        let net = Some(Ipv4Net {
            addr: Ipv4Addr::new(10, 0, 0, 5),
            prefix: 24,
        });
        assert_eq!(
            out,
            [
                NetEvent::Link {
                    index: 3,
                    name: Some("wlan0".into()),
                    up: true,
                    lower_up: true,
                    removed: false
                },
                NetEvent::Address {
                    index: 3,
                    net,
                    removed: false
                },
                NetEvent::Route {
                    default: true,
                    removed: true
                },
                NetEvent::Address {
                    index: 3,
                    net,
                    removed: true
                },
            ]
        );
    }

    #[test]
    fn malformed_netlink_input_is_tolerated() {
        let mut out = Vec::new();
        parse_messages(&[], &mut out);
        parse_messages(&[0xFF; 15], &mut out);
        // length shorter than the header, longer than the buffer
        let mut m = msg(rt::RTM_NEWLINK, &[0; 16], &[]);
        m[0..4].copy_from_slice(&8u32.to_ne_bytes());
        parse_messages(&m, &mut out);
        m[0..4].copy_from_slice(&999u32.to_ne_bytes());
        parse_messages(&m, &mut out);
        // truncated fixed header, bad attribute length
        parse_messages(&msg(rt::RTM_NEWLINK, &[0; 8], &[]), &mut out);
        let mut bad = msg(rt::RTM_NEWLINK, &[0; 16], &[(rt::IFLA_IFNAME, b"x\0")]);
        bad[32..34].copy_from_slice(&200u16.to_ne_bytes());
        parse_messages(&bad, &mut out);
        assert_eq!(
            out,
            [NetEvent::Link {
                index: 0,
                name: None,
                up: false,
                lower_up: false,
                removed: false
            }]
        );
        // every prefix of a valid buffer parses without panicking
        let full = msg(
            rt::RTM_NEWADDR,
            &[2, 24, 0, 0, 1, 0, 0, 0],
            &[(rt::IFA_LOCAL, &[1, 2, 3, 4])],
        );
        for n in 0..full.len() {
            parse_messages(&full[..n], &mut Vec::new());
        }
    }

    #[test]
    fn real_socket_and_addresses() {
        // no privilege needed; nothing is pending on a fresh socket
        let mut s = NetlinkSocket::open().unwrap();
        let mut out = Vec::new();
        s.read_events(&mut out).unwrap();
        let addrs = ipv4_addresses().unwrap();
        assert!(addrs.iter().all(|a| a.net.prefix <= 32));
    }

    #[test]
    fn monitor_posts_a_first_snapshot_and_stops() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let m = NetMonitor::start(r, None).unwrap();
        let mut status = None;
        for _ in 0..500 {
            status = m.take();
            if status.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(status.unwrap().hostname.as_deref(), Some("MiSTer"));
        drop(m);
    }
}
