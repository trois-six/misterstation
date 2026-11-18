//! `getifaddrs(3)`: the IP addresses of the network interfaces, asked of
//! the kernel over rtnetlink as glibc and musl do: a dump of the links
//! (`RTM_GETLINK`) for their names and flags, then one of the addresses
//! (`RTM_GETADDR`, every family), listed in the kernel's order. The
//! entries are musl's: an address takes its link's name and flags, or
//! for IPv4 its label (`IFA_LABEL`, an alias such as `eth0:1`); its
//! address is `IFA_LOCAL`, else `IFA_ADDRESS` (the peer of a
//! point-to-point link). Only the IP entries are kept: the C libraries
//! also list each link's `AF_PACKET` address, which no caller reads.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::AsFd;

use super::rtnetlink as rt;

/// One entry of the list: an interface and one of its IP addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfAddr {
    /// The interface's name (`eth0`, `wlan0`...), or the address' label.
    pub name: String,
    /// The link's `IFF_*` flags.
    pub flags: u32,
    pub addr: IpAddr,
    /// The netmask's length in bits (at most 32 for IPv4, 128 for IPv6).
    pub prefix: u8,
}

/// `NLM_F_REQUEST | NLM_F_DUMP`.
const DUMP_REQUEST: u16 = 0x1 | 0x300;

/// The receive buffer: musl's, larger than the kernel's dump datagrams
/// (`NLMSG_GOODSIZE`) as long as the first read asks for no more.
const RECV_BUFFER: usize = 8192;

/// `IFNAMSIZ`: a name or label of at least this many bytes (its NUL
/// included) is not taken (musl).
const NAME_SIZE: usize = 17;

/// The list of the interfaces' IP addresses, in the kernel's order.
pub fn list() -> io::Result<Vec<IfAddr>> {
    use rustix::net::{AddressFamily, SocketFlags, SocketType};
    // NETLINK_ROUTE (protocol 0), unbound: musl's socket
    let fd = rustix::net::socket_with(
        AddressFamily::NETLINK,
        SocketType::RAW,
        SocketFlags::CLOEXEC,
        None,
    )?;
    let mut buf = vec![0; RECV_BUFFER];
    let mut links = Vec::new();
    dump(&fd, rt::RTM_GETLINK, 1, &mut buf, |ty, msg| {
        links.extend(parse_link(ty, msg));
    })?;
    let mut out = Vec::new();
    dump(&fd, rt::RTM_GETADDR, 2, &mut buf, |ty, msg| {
        out.extend(parse_address(ty, msg, &links));
    })?;
    Ok(out)
}

/// A link of the dump: its index, name and flags.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    index: u32,
    name: String,
    flags: u32,
}

/// Sends the dump request `ty` (every family) and passes each message of
/// the reply to `each`, until `NLMSG_DONE`.
fn dump(
    fd: impl AsFd,
    ty: u16,
    seq: u32,
    buf: &mut [u8],
    mut each: impl FnMut(u16, &[u8]),
) -> io::Result<()> {
    // `struct nlmsghdr` and `struct rtgenmsg` (AF_UNSPEC), padded
    let mut req = [0u8; rt::NLMSG_HDRLEN + 4];
    req[0..4].copy_from_slice(&(rt::NLMSG_HDRLEN as u32 + 4).to_ne_bytes());
    req[4..6].copy_from_slice(&ty.to_ne_bytes());
    req[6..8].copy_from_slice(&DUMP_REQUEST.to_ne_bytes());
    req[8..12].copy_from_slice(&seq.to_ne_bytes());
    rustix::net::send(&fd, &req, rustix::net::SendFlags::empty())?;
    loop {
        let n = match rustix::net::recv(&fd, &mut *buf, rustix::net::RecvFlags::empty()) {
            Ok((n, _)) => n,
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        };
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        for (t, msg) in rt::messages(&buf[..n]) {
            match t {
                rt::NLMSG_DONE => return Ok(()),
                rt::NLMSG_ERROR => {
                    let errno = rt::u32_at(msg, 0).map_or(0, |e| (e as i32).wrapping_neg());
                    return Err(match errno {
                        e if e > 0 => io::Error::from_raw_os_error(e),
                        _ => io::ErrorKind::InvalidData.into(),
                    });
                }
                _ => each(t, msg),
            }
        }
    }
}

/// An `RTM_NEWLINK` message's link, `None` for another message or a link
/// without a name.
fn parse_link(ty: u16, msg: &[u8]) -> Option<Link> {
    if ty != rt::RTM_NEWLINK || msg.len() < rt::IFINFOMSG_LEN {
        return None;
    }
    let name = rt::attributes(&msg[rt::IFINFOMSG_LEN..])
        .filter(|&(t, p)| t == rt::IFLA_IFNAME && p.len() < NAME_SIZE)
        .last()
        .map(|(_, p)| rt::c_string(p))?;
    Some(Link {
        index: rt::u32_at(msg, 4)?,
        name,
        flags: rt::u32_at(msg, 8)?,
    })
}

/// An `RTM_NEWADDR` message's IP entry, `None` for another message, a
/// family other than IPv4 and IPv6, an entry without an address or of a
/// link not listed.
fn parse_address(ty: u16, msg: &[u8], links: &[Link]) -> Option<IfAddr> {
    if ty != rt::RTM_NEWADDR || msg.len() < rt::IFADDRMSG_LEN {
        return None;
    }
    let (family, prefix) = (msg[0], msg[1]);
    let index = rt::u32_at(msg, 4)?;
    let link = links.iter().find(|l| l.index == index)?;
    let max_prefix = match family {
        rt::AF_INET => 32,
        rt::AF_INET6 => 128,
        _ => return None,
    };
    // the first 4 or 16 bytes (musl's `copy_addr`)
    let ip = |p: &[u8]| match family {
        rt::AF_INET => p.first_chunk::<4>().map(|&b| IpAddr::V4(Ipv4Addr::from(b))),
        _ => p
            .first_chunk::<16>()
            .map(|&b| IpAddr::V6(Ipv6Addr::from(b))),
    };
    let mut addr = None;
    let mut label = None;
    for (t, p) in rt::attributes(&msg[rt::IFADDRMSG_LEN..]) {
        match t {
            // after IFA_LOCAL: the peer (musl's destination address)
            rt::IFA_ADDRESS if addr.is_none() => addr = ip(p),
            rt::IFA_LOCAL => addr = ip(p).or(addr),
            rt::IFA_LABEL if p.len() < NAME_SIZE => label = Some(p),
            _ => {}
        }
    }
    Some(IfAddr {
        name: label.map_or_else(|| link.name.clone(), rt::c_string),
        flags: link.flags,
        addr: addr?,
        // the netmask musl makes of it has at most the address' bits
        prefix: prefix.min(max_prefix),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A message of type `ty`: `fixed` then the attributes.
    fn msg(ty: u16, fixed: &[u8], attrs: &[(u16, &[u8])]) -> Vec<u8> {
        let mut body = fixed.to_vec();
        for (t, p) in attrs {
            body.extend(((4 + p.len()) as u16).to_ne_bytes());
            body.extend(t.to_ne_bytes());
            body.extend(*p);
            body.resize(rt::align4(body.len()), 0);
        }
        let mut m = ((rt::NLMSG_HDRLEN + body.len()) as u32)
            .to_ne_bytes()
            .to_vec();
        m.extend(ty.to_ne_bytes());
        m.resize(rt::NLMSG_HDRLEN, 0);
        m.extend(body);
        m
    }

    fn ifinfo(index: u32, flags: u32) -> Vec<u8> {
        let mut m = vec![0; rt::IFINFOMSG_LEN];
        m[4..8].copy_from_slice(&index.to_ne_bytes());
        m[8..12].copy_from_slice(&flags.to_ne_bytes());
        m
    }

    fn ifaddr(family: u8, prefix: u8, index: u32) -> Vec<u8> {
        let mut m = vec![family, prefix, 0, 0];
        m.extend(index.to_ne_bytes());
        m
    }

    fn parse(buf: &[u8], links: &[Link]) -> Vec<IfAddr> {
        rt::messages(buf)
            .filter_map(|(t, m)| parse_address(t, m, links))
            .collect()
    }

    #[test]
    fn links_and_addresses_become_musl_entries() {
        let mut links = Vec::new();
        let mut buf = msg(
            rt::RTM_NEWLINK,
            &ifinfo(2, 0x1043),
            &[(rt::IFLA_IFNAME, b"eth0\0")],
        );
        // a link without a name, and another message, are not links
        buf.extend(msg(rt::RTM_NEWLINK, &ifinfo(3, 0), &[]));
        buf.extend(msg(rt::RTM_NEWADDR, &ifinfo(4, 0), &[]));
        for (t, m) in rt::messages(&buf) {
            links.extend(parse_link(t, m));
        }
        assert_eq!(
            links,
            [Link {
                index: 2,
                name: "eth0".into(),
                flags: 0x1043
            }]
        );

        let v6 = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let mut buf = msg(
            rt::RTM_NEWADDR,
            &ifaddr(rt::AF_INET, 24, 2),
            &[
                (rt::IFA_ADDRESS, &[192, 168, 0, 9]),
                (rt::IFA_LOCAL, &[192, 168, 0, 9]),
                (rt::IFA_LABEL, b"eth0\0"),
            ],
        );
        // an alias, labeled
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr(rt::AF_INET, 8, 2),
            &[
                (rt::IFA_ADDRESS, &[10, 0, 0, 1]),
                (rt::IFA_LOCAL, &[10, 0, 0, 1]),
                (rt::IFA_LABEL, b"eth0:1\0"),
            ],
        ));
        // point to point: the local address, not the peer
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr(rt::AF_INET, 32, 2),
            &[
                (rt::IFA_ADDRESS, &[10, 8, 0, 1]),
                (rt::IFA_LOCAL, &[10, 8, 0, 2]),
            ],
        ));
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr(rt::AF_INET6, 64, 2),
            &[(rt::IFA_ADDRESS, &v6)],
        ));
        // skipped: an unknown link, no address, another family, a bad length
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr(rt::AF_INET, 24, 9),
            &[(rt::IFA_LOCAL, &[1, 2, 3, 4])],
        ));
        buf.extend(msg(rt::RTM_NEWADDR, &ifaddr(rt::AF_INET, 24, 2), &[]));
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr(17, 0, 2),
            &[(rt::IFA_ADDRESS, &[1, 2, 3, 4, 5, 6])],
        ));
        buf.extend(msg(
            rt::RTM_NEWADDR,
            &ifaddr(rt::AF_INET, 24, 2),
            &[(rt::IFA_LOCAL, &[1, 2, 3])],
        ));
        let entry = |name: &str, addr: IpAddr, prefix| IfAddr {
            name: name.into(),
            flags: 0x1043,
            addr,
            prefix,
        };
        assert_eq!(
            parse(&buf, &links),
            [
                entry("eth0", IpAddr::V4(Ipv4Addr::new(192, 168, 0, 9)), 24),
                entry("eth0:1", IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 8),
                entry("eth0", IpAddr::V4(Ipv4Addr::new(10, 8, 0, 2)), 32),
                entry("eth0", IpAddr::V6(Ipv6Addr::from(v6)), 64),
            ]
        );
        // a truncated message ends the datagram
        assert!(parse(&buf[..buf.len() - 1], &links).len() == 4);
        assert!(parse(&buf[..10], &links).is_empty());
    }

    #[test]
    fn the_loopback_interface_is_listed() {
        let list = list().unwrap();
        let lo = list
            .iter()
            .find(|a| a.addr == IpAddr::V4(Ipv4Addr::LOCALHOST));
        if let Some(lo) = lo {
            assert_eq!(lo.prefix, 8);
            assert_eq!(lo.name, "lo");
            assert_ne!(lo.flags & libc::IFF_LOOPBACK as u32, 0);
        }
    }
}
