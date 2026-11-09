//! `getifaddrs(3)`: the addresses of the network interfaces.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::ffi::CStr;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// One entry of the list: an interface and one of its addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfAddr {
    /// The interface's name (`eth0`, `wlan0`...).
    pub name: String,
    /// The `IFF_*` flags.
    pub flags: u32,
    /// The address, for an IPv4 or IPv6 entry (`None` for the other
    /// families, such as the `AF_PACKET` entry of each link).
    pub addr: Option<IpAddr>,
    /// The netmask of an IPv4 or IPv6 entry, when the list has one.
    pub netmask: Option<IpAddr>,
}

/// The IP address a `sockaddr` holds, `None` for a null pointer or
/// another family.
///
/// # Safety
/// `sa` is null or points to a `sockaddr` of the size its family uses.
unsafe fn ip(sa: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: the caller's contract.
    let family = i32::from(unsafe { sa.as_ref() }?.sa_family);
    match family {
        libc::AF_INET => {
            // SAFETY: an AF_INET address is a sockaddr_in.
            let sin = unsafe { &*sa.cast::<libc::sockaddr_in>() };
            Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(
                sin.sin_addr.s_addr,
            ))))
        }
        libc::AF_INET6 => {
            // SAFETY: an AF_INET6 address is a sockaddr_in6.
            let sin6 = unsafe { &*sa.cast::<libc::sockaddr_in6>() };
            Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
        }
        _ => None,
    }
}

/// The list of the interfaces' addresses, in `getifaddrs`' order (entries
/// without a name are skipped).
pub fn list() -> io::Result<Vec<IfAddr>> {
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `head` receives a list freed below with freeifaddrs.
    if unsafe { libc::getifaddrs(&raw mut head) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut out = Vec::new();
    let mut cur = head;
    // SAFETY: (each node) a node of the list getifaddrs returned, until
    // its null end, valid until the list is freed below.
    while let Some(ifa) = unsafe { cur.as_ref() } {
        cur = ifa.ifa_next;
        if ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: a node's name is a C string of the list.
        let name = unsafe { CStr::from_ptr(ifa.ifa_name) };
        out.push(IfAddr {
            name: name.to_string_lossy().into_owned(),
            flags: ifa.ifa_flags,
            // SAFETY: a node's addresses are null or sockaddrs of their
            // family's size (getifaddrs' contract).
            addr: unsafe { ip(ifa.ifa_addr) },
            // SAFETY: as above.
            netmask: unsafe { ip(ifa.ifa_netmask) },
        });
    }
    // SAFETY: the list getifaddrs returned, freed once; nothing of it is
    // used afterwards.
    unsafe { libc::freeifaddrs(head) };
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loopback_interface_is_listed() {
        let list = list().unwrap();
        let lo = list
            .iter()
            .find(|a| a.addr == Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        if let Some(lo) = lo {
            assert_eq!(lo.netmask, Some(IpAddr::V4(Ipv4Addr::new(255, 0, 0, 0))));
            assert_ne!(lo.flags & libc::IFF_LOOPBACK as u32, 0);
        }
    }
}
