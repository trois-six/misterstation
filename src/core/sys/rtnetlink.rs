//! rtnetlink messages (`<linux/netlink.h>`, `<linux/rtnetlink.h>`): the
//! constants and the bounds-checked parsing shared by the interface list
//! ([`super::ifaddrs`]) and MiSTer's network events
//! (`app::mister::system::net`).

/// `NLMSG_HDRLEN`.
pub const NLMSG_HDRLEN: usize = 16;
pub const NLMSG_ERROR: u16 = 2;
pub const NLMSG_DONE: u16 = 3;
pub const RTM_NEWLINK: u16 = 16;
pub const RTM_DELLINK: u16 = 17;
pub const RTM_GETLINK: u16 = 18;
pub const RTM_NEWADDR: u16 = 20;
pub const RTM_DELADDR: u16 = 21;
pub const RTM_GETADDR: u16 = 22;
/// `sizeof(struct ifinfomsg)`.
pub const IFINFOMSG_LEN: usize = 16;
/// `sizeof(struct ifaddrmsg)`.
pub const IFADDRMSG_LEN: usize = 8;
pub const IFLA_IFNAME: u16 = 3;
pub const IFA_ADDRESS: u16 = 1;
pub const IFA_LOCAL: u16 = 2;
pub const IFA_LABEL: u16 = 3;
pub const IFF_UP: u32 = 0x1;
pub const IFF_LOWER_UP: u32 = 0x1_0000;
pub const AF_INET: u8 = 2;
pub const AF_INET6: u8 = 10;

/// `NLMSG_ALIGN` / `RTA_ALIGN`.
pub fn align4(n: usize) -> usize {
    (n + 3) & !3
}

pub fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The messages of a datagram: `(type, payload after the header)`. A
/// malformed or truncated message ends them.
pub fn messages(buf: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at + NLMSG_HDRLEN > buf.len() {
            return None;
        }
        let len = u32_at(buf, at)? as usize;
        let ty = u16_at(buf, at + 4)?;
        if len < NLMSG_HDRLEN || at + len > buf.len() {
            return None;
        }
        let msg = &buf[at + NLMSG_HDRLEN..at + len];
        at += align4(len);
        Some((ty, msg))
    })
}

/// The `rtattr`s after a fixed header: `(type, payload)`. A malformed one
/// ends them.
pub fn attributes(body: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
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

/// A C string attribute (`IFLA_IFNAME`, `IFA_LABEL`): up to its first NUL,
/// lossily decoded.
pub fn c_string(payload: &[u8]) -> String {
    let end = payload
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(payload.len());
    String::from_utf8_lossy(&payload[..end]).into_owned()
}
