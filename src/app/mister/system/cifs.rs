//! Network shares (CIFS/SMB) mounted by MiSTerStation (not part of ES).
//!
//! MiSTer's way is `Scripts/cifs_mount.sh` (2.2.5) and `cifs_umount.sh`
//! (2.2.2), configured by `/media/fat/Scripts/cifs_mount.ini`. The same
//! `cifs_mount.ini` is read here, with the scripts' keys, defaults and
//! parsing, so both tools mount the same shares at the same places and
//! either can unmount what the other mounted. The mount itself is a
//! `mount(2)` call with the options BusyBox `mount -t cifs` would pass
//! (`unc=`, `prefixpath=`, `ip=`; the kernel has CIFS built in and the
//! image has no `mount.cifs`), never a script:
//!
//! * `LOCAL_DIR` (default `cifs`) under `BASE_PATH` (`/media/fat`), where
//!   Main_MiSTer and the cores look for games (`/media/fat/cifs/games`);
//!   several directories separated by `|`, or `*` for every directory;
//! * with several directories and `SINGLE_CIFS_CONNECTION` (default), one
//!   mount on `/tmp/cifs_mount` and bind mounts from it;
//! * the server name is resolved by DNS (`getaddrinfo`), then NetBIOS (the
//!   image's `nmblookup` binary, with the firewall opened for its answer
//!   as the script does); `WAIT_FOR_SERVER` retries each second up to
//!   `SERVER_WAIT_TIMEOUT_SECONDS`;
//! * `MOUNT_AT_BOOT`: mounted when MiSTerStation starts for the first time
//!   after boot ([`mount_at_boot`], called by `persist`'s boot tasks),
//!   waiting for the network on rtnetlink events. MiSTerStation adds no
//!   line to `user-startup.sh`; when the script's own boot entry is there,
//!   the script mounts and MiSTerStation does not race it.
//!
//! Every call blocks (`mount(2)` on an unreachable server can take tens of
//! seconds and cannot be interrupted): menus run them through a
//! [`Job`](super::services::Job), which a popped menu does not wait for.
//! Nothing is read or kept while no menu or boot task calls them; the
//! status costs one read of `/proc/self/mounts` (1 to 2 KB), the INI
//! (under 2 KB) and `/proc/filesystems`.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::atomic::write_atomic;
use super::net::{self, NetStatus};
use super::services::{self, Cmd, Host};
use super::{Roots, cstring};

/// The configuration file of `cifs_mount.sh`.
pub const INI: &str = "/media/fat/Scripts/cifs_mount.ini";
/// The shared mount of `SINGLE_CIFS_CONNECTION` (`/tmp/<script name>`).
pub const TEMP_MOUNT: &str = "/tmp/cifs_mount";
const USER_STARTUP: &str = "/media/fat/linux/user-startup.sh";
const INIT_SERVICE: &str = "/etc/init.d/S99cifs_mount";
const IPTABLES: &str = "/usr/sbin/iptables";
const NMBLOOKUP: &str = "/usr/bin/nmblookup";

/// The keys of `cifs_mount.ini` (`cifs_mount.sh`'s, then
/// `cifs_umount.sh`'s `LAZY_UNMOUNT_ON_BUSY`) and their defaults.
pub const KEYS: [(&str, &str); 22] = [
    ("SERVER", ""),
    ("SHARE", "MiSTer"),
    ("SHARE_DIRECTORY", ""),
    ("USERNAME", ""),
    ("PASSWORD", ""),
    ("DOMAIN", ""),
    ("LOCAL_DIR", "cifs"),
    ("ADDITIONAL_MOUNT_OPTIONS", ""),
    ("WAIT_FOR_SERVER", "false"),
    ("MOUNT_AT_BOOT", "false"),
    ("BASE_PATH", "/media/fat"),
    ("SINGLE_CIFS_CONNECTION", "true"),
    (
        "SPECIAL_DIRECTORIES",
        "config|linux|System Volume Information",
    ),
    ("BOOT_START_DELAY_SECONDS", "8"),
    ("NETWORK_READY_TIMEOUT_SECONDS", "45"),
    ("DEFAULT_ROUTE_READY_TIMEOUT_SECONDS", "30"),
    ("DUAL_INTERFACE_SETTLE_SECONDS", "5"),
    ("SERVER_WAIT_TIMEOUT_SECONDS", "60"),
    ("BOOT_LOG_PATH", "/tmp/cifs_mount.log"),
    ("RESTART_NTP_AFTER_BOOT_MOUNT", "auto"),
    ("NTP_INIT_SCRIPT", "/etc/init.d/S49ntp"),
    ("LAZY_UNMOUNT_ON_BUSY", "true"),
];

fn key_index(key: &str) -> Option<usize> {
    KEYS.iter().position(|(k, _)| *k == key)
}

/// `trim_ini_field`: spaces and tabs at both ends.
fn trim_field(s: &str) -> &str {
    s.trim_matches([' ', '\t'])
}

/// `load_cifs_ini` on one line: `(key, value)` when it assigns a key.
fn parse_line(line: &str) -> Option<(usize, String)> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let (key, value) = line.split_once('=')?;
    let key = trim_field(key);
    if key.is_empty() || key.starts_with('#') {
        return None;
    }
    let index = key_index(key)?;
    let value = trim_field(value);
    let value = if let Some(v) = value.strip_prefix('"') {
        v.split('"').next().unwrap_or("")
    } else if let Some(v) = value.strip_prefix('\'') {
        v.split('\'').next().unwrap_or("")
    } else {
        value
    };
    Some((index, value.to_owned()))
}

/// Errors of the network shares.
#[derive(Debug)]
pub enum CifsError {
    /// No `SERVER`.
    NotConfigured,
    /// The kernel has no CIFS (`/proc/filesystems`).
    NoKernelSupport,
    /// No IPv4 address after `NETWORK_READY_TIMEOUT_SECONDS` (boot).
    NetworkNotReady,
    /// No default route after `DEFAULT_ROUTE_READY_TIMEOUT_SECONDS` (boot).
    NoDefaultRoute,
    /// The server name did not resolve.
    ServerNotFound(String),
    /// The server did not answer (`WAIT_FOR_SERVER` with an address).
    ServerUnreachable(String),
    /// A value `cifs_mount.ini` cannot hold.
    Invalid(String),
    Io(io::Error),
}

impl std::fmt::Display for CifsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => f.write_str("no server configured"),
            Self::NoKernelSupport => f.write_str("the kernel does not support CIFS"),
            Self::NetworkNotReady => f.write_str("network not ready"),
            Self::NoDefaultRoute => f.write_str("no default route"),
            Self::ServerNotFound(s) => write!(f, "{s} not found"),
            Self::ServerUnreachable(s) => write!(f, "{s} not reachable"),
            Self::Invalid(why) => f.write_str(why),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for CifsError {}

impl From<io::Error> for CifsError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// `cifs_mount.ini`: the raw value of each of [`KEYS`], as the scripts
/// hold them (numbers and booleans are interpreted when used).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CifsConfig {
    values: Vec<String>,
}

impl Default for CifsConfig {
    fn default() -> Self {
        Self {
            values: KEYS.iter().map(|(_, d)| (*d).to_owned()).collect(),
        }
    }
}

impl CifsConfig {
    /// Parses an INI as `load_cifs_ini` does: `KEY=value` lines (key and
    /// value trimmed of spaces and tabs, a trailing CR dropped), known
    /// keys only, `#` keys skipped, a value starting with a quote cut at
    /// the next same quote; the last assignment wins, missing keys keep
    /// the scripts' defaults.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for line in text.split('\n') {
            if let Some((i, value)) = parse_line(line) {
                config.values[i] = value;
            }
        }
        config
    }

    /// Reads [`INI`]; the defaults (and `false`) when it does not exist.
    pub fn load(roots: &Roots) -> (Self, bool) {
        match std::fs::read(roots.map(INI)) {
            Ok(data) => (Self::parse(&String::from_utf8_lossy(&data)), true),
            Err(_) => (Self::default(), false),
        }
    }

    /// The raw value of `key` (one of [`KEYS`]).
    pub fn get(&self, key: &str) -> &str {
        key_index(key).map_or("", |i| &self.values[i])
    }

    /// Sets `key`. Values with a double quote or a line break cannot be
    /// written back (the INI quotes them with `"`).
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), CifsError> {
        let i = key_index(key).ok_or_else(|| CifsError::Invalid(format!("unknown key {key}")))?;
        if value.contains(['"', '\n', '\r', '\0']) {
            return Err(CifsError::Invalid(format!("invalid character in {key}")));
        }
        if matches!(key, "USERNAME" | "DOMAIN") && value.contains(',') {
            return Err(CifsError::Invalid(format!("{key} cannot contain a comma")));
        }
        self.values[i] = value.to_owned();
        Ok(())
    }

    /// `[ "$X" == "true" ]`.
    pub fn flag(&self, key: &str) -> bool {
        self.get(key) == "true"
    }

    /// A number of seconds: the default when empty or not all digits.
    pub fn seconds(&self, key: &str) -> u32 {
        let digits = |s: &str| {
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .then(|| s.parse::<u32>().unwrap_or(u32::MAX))
        };
        digits(self.get(key))
            .or_else(|| {
                let default = KEYS
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or("0", |(_, d)| *d);
                digits(default)
            })
            .unwrap_or(0)
    }

    pub fn server(&self) -> &str {
        self.get("SERVER")
    }

    /// Whether a server is set (`cifs_mount.sh` stops otherwise).
    pub fn is_configured(&self) -> bool {
        !self.server().is_empty()
    }

    pub fn mount_at_boot(&self) -> bool {
        self.flag("MOUNT_AT_BOOT")
    }

    /// The `-o` options of `cifs_mount.sh` before the additional ones:
    /// `sec=none` without a user, else `username=`, `password=` (commas
    /// doubled, the kernel's escape; the script passes them as they are,
    /// which cuts the password) and `domain=`.
    pub fn credentials(&self) -> String {
        let user = self.get("USERNAME");
        if user.is_empty() {
            return "sec=none".into();
        }
        let mut s = format!(
            "username={user},password={}",
            self.get("PASSWORD").replace(',', ",,")
        );
        let domain = self.get("DOMAIN");
        if !domain.is_empty() {
            s.push_str(",domain=");
            s.push_str(domain);
        }
        s
    }

    /// `//server/share[/directory]` with `server` given (resolved).
    pub fn source(&self, server: &str) -> String {
        let mut s = format!("//{server}/{}", self.get("SHARE"));
        let dir = self.get("SHARE_DIRECTORY");
        if !dir.is_empty() {
            s.push('/');
            s.push_str(dir);
        }
        s
    }

    /// `SPECIAL_DIRECTORIES`, never mounted over with `LOCAL_DIR=*`.
    fn special(&self) -> Vec<&str> {
        self.get("SPECIAL_DIRECTORIES").split('|').collect()
    }

    /// `LOCAL_DIR` split on `|`, empty parts dropped (the script would
    /// mount over `BASE_PATH` itself for an empty part).
    fn local_dirs(&self) -> Vec<&str> {
        self.get("LOCAL_DIR")
            .split('|')
            .filter(|d| !d.is_empty())
            .collect()
    }

    /// `BASE_PATH/dir` in the real layout.
    fn target(&self, dir: &str) -> String {
        format!("{}/{dir}", self.get("BASE_PATH"))
    }

    /// Writes the changed values to [`INI`], keeping its other lines (see
    /// [`edit_ini`]).
    pub fn save(&self, roots: &Roots) -> Result<(), CifsError> {
        let path = roots.map(INI);
        let text = match std::fs::read(&path) {
            Ok(d) => String::from_utf8_lossy(&d).into_owned(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        let edited = edit_ini(&text, self);
        if edited != text {
            write_atomic(&path, edited.as_bytes(), None)?;
        }
        Ok(())
    }
}

/// `text` (a `cifs_mount.ini`) with each value that differs from `config`
/// rewritten as `KEY="value"` on the line that set it last, or appended.
pub fn edit_ini(text: &str, config: &CifsConfig) -> String {
    let current = CifsConfig::parse(text);
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    for (i, (key, _)) in KEYS.iter().enumerate() {
        if current.values[i] == config.values[i] {
            continue;
        }
        let new_line = format!("{key}=\"{}\"", config.values[i]);
        let last = lines
            .iter()
            .rposition(|l| parse_line(l.trim_end_matches('\n')).is_some_and(|(j, _)| j == i));
        match last {
            Some(n) => {
                let eol = if lines[n].ends_with('\n') { "\n" } else { "" };
                lines[n] = format!("{new_line}{eol}");
            }
            None => {
                if let Some(l) = lines.last_mut()
                    && !l.ends_with('\n')
                {
                    l.push('\n');
                }
                lines.push(format!("{new_line}\n"));
            }
        }
    }
    lines.concat()
}

// ---------------------------------------------------------------------
// Mount table
// ---------------------------------------------------------------------

/// A line of `/proc/self/mounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    pub source: String,
    pub target: String,
    pub fstype: String,
}

/// Undoes the kernel's octal escapes (`\040` for a space...).
fn unescape(field: &str) -> String {
    let b = field.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            out.push((b[i + 1] - b'0') << 6 | (b[i + 2] - b'0') << 3 | (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Escapes a mount table field as the kernel does.
pub fn escape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    for c in field.chars() {
        match c {
            ' ' | '\t' | '\n' | '\\' => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Parses `/proc/self/mounts`.
pub fn parse_mounts(text: &str) -> Vec<MountEntry> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            Some(MountEntry {
                source: unescape(f.next()?),
                target: unescape(f.next()?),
                fstype: f.next()?.to_owned(),
            })
        })
        .collect()
}

/// The current mounts.
pub fn mounts(roots: &Roots) -> Vec<MountEntry> {
    std::fs::read(roots.proc_dir.join("self/mounts"))
        .map(|d| parse_mounts(&String::from_utf8_lossy(&d)))
        .unwrap_or_default()
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn entry_for<'a>(table: &'a [MountEntry], target: &Path) -> Option<&'a MountEntry> {
    let t = path_str(target);
    table.iter().rev().find(|e| e.target == t)
}

/// Whether the kernel has CIFS (`/proc/filesystems`).
pub fn kernel_supports_cifs(roots: &Roots) -> bool {
    std::fs::read_to_string(roots.proc_dir.join("filesystems")).is_ok_and(|t| {
        t.lines()
            .any(|l| l == "cifs" || l.ends_with(" cifs") || l.ends_with("\tcifs"))
    })
}

// ---------------------------------------------------------------------
// System calls
// ---------------------------------------------------------------------

/// `mount(2)`/`umount2(2)`, name resolution and network waits, replaceable
/// in tests.
pub trait MountSys: Sync {
    /// `mount(source, target, fstype, flags, data)`.
    fn mount(
        &self,
        source: &str,
        target: &Path,
        fstype: Option<&str>,
        flags: u64,
        data: Option<&str>,
    ) -> io::Result<()>;
    /// `umount2(target, flags)`.
    fn umount(&self, target: &Path, flags: i32) -> io::Result<()>;
    /// The first IPv4 address of `name` (`getaddrinfo`: `/etc/hosts`, then
    /// DNS).
    fn resolve(&self, name: &str) -> Option<Ipv4Addr>;
    /// Whether the server answers on the SMB ports (445, else 139), within
    /// a second each.
    fn reachable(&self, addr: Ipv4Addr) -> bool;
    /// Waits until `ready` holds for the network status, taking a new
    /// snapshot after each rtnetlink event, and returns that status;
    /// `None` after `timeout` (`None`: no limit).
    fn wait_network(
        &self,
        roots: &Roots,
        timeout: Option<Duration>,
        ready: &dyn Fn(&NetStatus) -> bool,
    ) -> Option<NetStatus>;
}

/// The real system calls.
pub struct SysMount;

impl MountSys for SysMount {
    fn mount(
        &self,
        source: &str,
        target: &Path,
        fstype: Option<&str>,
        flags: u64,
        data: Option<&str>,
    ) -> io::Result<()> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "NUL byte");
        let src = std::ffi::CString::new(source).map_err(|_| invalid())?;
        let tgt = cstring(target)?;
        let ty = fstype
            .map(std::ffi::CString::new)
            .transpose()
            .map_err(|_| invalid())?;
        let dat = data
            .map(std::ffi::CString::new)
            .transpose()
            .map_err(|_| invalid())?;
        // SAFETY: valid NUL-terminated strings or NULL.
        let r = unsafe {
            libc::mount(
                src.as_ptr(),
                tgt.as_ptr(),
                ty.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                flags as libc::c_ulong,
                dat.as_ref().map_or(std::ptr::null(), |c| c.as_ptr().cast()),
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn umount(&self, target: &Path, flags: i32) -> io::Result<()> {
        let tgt = cstring(target)?;
        // SAFETY: valid path.
        if unsafe { libc::umount2(tgt.as_ptr(), flags) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn resolve(&self, name: &str) -> Option<Ipv4Addr> {
        (name, 0u16).to_socket_addrs().ok()?.find_map(|a| match a {
            SocketAddr::V4(v4) => Some(*v4.ip()),
            SocketAddr::V6(_) => None,
        })
    }

    fn reachable(&self, addr: Ipv4Addr) -> bool {
        [445u16, 139].iter().any(|&port| {
            TcpStream::connect_timeout(&SocketAddr::from((addr, port)), Duration::from_secs(1))
                .is_ok()
        })
    }

    fn wait_network(
        &self,
        roots: &Roots,
        timeout: Option<Duration>,
        ready: &dyn Fn(&NetStatus) -> bool,
    ) -> Option<NetStatus> {
        use std::os::fd::{AsFd, AsRawFd};
        let check = || Some(net::snapshot(roots)).filter(|s| ready(s));
        // subscribe before the first snapshot so no change is missed
        let socket = net::NetlinkSocket::open();
        let start = Instant::now();
        let mut events = Vec::new();
        let Ok(mut socket) = socket else {
            return check();
        };
        loop {
            if let Some(s) = check() {
                return Some(s);
            }
            let wait_ms = match timeout {
                None => -1,
                Some(t) => match t.checked_sub(start.elapsed()) {
                    Some(left) if !left.is_zero() => left.as_millis().min(i32::MAX as u128) as i32,
                    _ => return None,
                },
            };
            let mut pfd = libc::pollfd {
                fd: socket.as_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd.
            let r = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
            if r == 0 {
                return check();
            }
            events.clear();
            if r < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                return check();
            }
            if socket.read_events(&mut events).is_err() {
                return check();
            }
        }
    }
}

// ---------------------------------------------------------------------
// mount(2) arguments
// ---------------------------------------------------------------------

/// `mount(2)` flags (`<linux/mount.h>`).
mod ms {
    pub const RDONLY: u64 = 1;
    pub const NOSUID: u64 = 2;
    pub const NODEV: u64 = 4;
    pub const NOEXEC: u64 = 8;
    pub const SYNCHRONOUS: u64 = 16;
    pub const MANDLOCK: u64 = 64;
    pub const DIRSYNC: u64 = 128;
    pub const NOATIME: u64 = 1024;
    pub const NODIRATIME: u64 = 2048;
    pub const BIND: u64 = 4096;
    pub const SILENT: u64 = 32768;
    pub const RELATIME: u64 = 1 << 21;
    pub const STRICTATIME: u64 = 1 << 24;
    pub const LAZYTIME: u64 = 1 << 25;
}

/// `umount2` flag: detach now, clean up when no longer busy.
const MNT_DETACH: i32 = 2;

/// The generic mount options BusyBox `mount` turns into flags (set or
/// cleared); the rest goes to the file system.
const FLAG_OPTIONS: [(&str, u64, bool); 24] = [
    ("ro", ms::RDONLY, true),
    ("rw", ms::RDONLY, false),
    ("nosuid", ms::NOSUID, true),
    ("suid", ms::NOSUID, false),
    ("nodev", ms::NODEV, true),
    ("dev", ms::NODEV, false),
    ("noexec", ms::NOEXEC, true),
    ("exec", ms::NOEXEC, false),
    ("sync", ms::SYNCHRONOUS, true),
    ("async", ms::SYNCHRONOUS, false),
    ("dirsync", ms::DIRSYNC, true),
    ("mand", ms::MANDLOCK, true),
    ("nomand", ms::MANDLOCK, false),
    ("noatime", ms::NOATIME, true),
    ("atime", ms::NOATIME, false),
    ("nodiratime", ms::NODIRATIME, true),
    ("diratime", ms::NODIRATIME, false),
    ("relatime", ms::RELATIME, true),
    ("norelatime", ms::RELATIME, false),
    ("strictatime", ms::STRICTATIME, true),
    ("lazytime", ms::LAZYTIME, true),
    ("nolazytime", ms::LAZYTIME, false),
    ("silent", ms::SILENT, true),
    ("loud", ms::SILENT, false),
];

/// Options of `fstab` meaning nothing to the kernel, dropped by `mount`.
const IGNORED_OPTIONS: [&str; 9] = [
    "defaults", "auto", "noauto", "user", "users", "nouser", "owner", "group", "nofail",
];

/// What `mount(2)` gets for a CIFS mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountArgs {
    pub flags: u64,
    pub data: String,
}

/// The `mount(2)` flags and data BusyBox `mount -t cifs <source> -o
/// <credentials>,<additional>` passes: generic options as flags, the
/// others in order, then `unc=\\host\share` (`prefixpath=` for a deeper
/// source) and `ip=<addr>` unless given. `None` when `source` is not
/// `//host/share[/path]`.
pub fn mount_args(
    source: &str,
    credentials: &str,
    additional: &str,
    addr: Ipv4Addr,
) -> Option<MountArgs> {
    let rest = source
        .strip_prefix("//")
        .or_else(|| source.strip_prefix("\\\\"))?;
    let host_end = rest.find(['/', '\\'])?;
    let (host, after) = (&rest[..host_end], &rest[host_end + 1..]);
    if host.is_empty() || after.is_empty() {
        return None;
    }
    let share_end = after.find(['/', '\\']).unwrap_or(after.len());
    let share = &after[..share_end];
    if share.is_empty() {
        return None;
    }
    let prefix = after.get(share_end + 1..).unwrap_or("");

    let mut flags = 0u64;
    let mut data: Vec<String> = vec![credentials.to_owned()];
    let mut has_ip = false;
    for opt in additional.split(',').filter(|o| !o.is_empty()) {
        if let Some(&(_, bit, set)) = FLAG_OPTIONS.iter().find(|(n, _, _)| *n == opt) {
            if set {
                flags |= bit;
            } else {
                flags &= !bit;
            }
            continue;
        }
        if IGNORED_OPTIONS.contains(&opt)
            || opt == "_netdev"
            || opt.starts_with("comment=")
            || opt.starts_with("x-")
        {
            continue;
        }
        has_ip |= opt.starts_with("ip=") || opt.starts_with("addr=");
        data.push(opt.to_owned());
    }
    data.push(format!("unc=\\\\{host}\\{share}"));
    if !prefix.is_empty() {
        data.push(format!("prefixpath={prefix}"));
    }
    if !has_ip {
        data.push(format!("ip={addr}"));
    }
    data.retain(|d| !d.is_empty());
    Some(MountArgs {
        flags,
        data: data.join(","),
    })
}

/// `^[0-9]{1,3}(\.[0-9]{1,3}){3}$` (the script's test), as an address
/// (octets read in decimal; `None` above 255).
pub fn parse_ipv4_literal(s: &str) -> Option<Option<Ipv4Addr>> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4
        || !parts
            .iter()
            .all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let mut octets = [0u8; 4];
    for (o, p) in octets.iter_mut().zip(&parts) {
        match p.parse::<u16>() {
            Ok(v) if v <= 255 => *o = v as u8,
            _ => return Some(None),
        }
    }
    Some(Some(Ipv4Addr::from(octets)))
}

/// The address of the first `a.b.c.d NAME<00>` line of `nmblookup`.
pub fn parse_nmblookup(output: &str) -> Option<Ipv4Addr> {
    output.lines().find_map(|l| {
        let first = l.split_ascii_whitespace().next()?;
        if !first.split('.').next()?.bytes().all(|b| b.is_ascii_digit()) || !first.contains('.') {
            return None;
        }
        first.parse().ok()
    })
}

// ---------------------------------------------------------------------
// Mounting
// ---------------------------------------------------------------------

/// What a mount or unmount did, per target (the scripts' labels: the
/// local directory, or the source for the shared mount). For an unmount,
/// `mounted` lists what was unmounted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MountReport {
    pub mounted: Vec<String>,
    pub already: Vec<String>,
    pub failed: Vec<(String, String)>,
    /// Shares are in place (nothing failed, something mounted or already
    /// there).
    pub ok: bool,
}

impl MountReport {
    fn finish(mut self) -> Self {
        self.ok = self.failed.is_empty() && !(self.mounted.is_empty() && self.already.is_empty());
        self
    }
}

/// Whether the network status has a global IPv4 address on an interface
/// (`ip -o -4 addr show up scope global`).
fn global_ipv4_count(status: &NetStatus) -> usize {
    status
        .interfaces
        .iter()
        .filter(|i| i.kind != net::LinkKind::Loopback)
        .filter(|i| {
            i.ipv4.iter().any(|a| {
                let o = a.addr.octets();
                !a.addr.is_loopback() && !(o[0] == 169 && o[1] == 254)
            })
        })
        .count()
}

fn timeout(seconds: u32) -> Option<Duration> {
    (seconds > 0).then(|| Duration::from_secs(u64::from(seconds)))
}

struct Mounter<'a, 'h> {
    host: &'a Host<'h>,
    config: &'a CifsConfig,
    addr: Ipv4Addr,
    report: MountReport,
}

impl Mounter<'_, '_> {
    fn label_of(target: &str) -> String {
        target.rsplit('/').next().unwrap_or(target).to_owned()
    }

    /// `mount_cifs_target`.
    fn cifs(&mut self, source: &str, target: &str, label: String) -> bool {
        let path = self.host.path(target);
        let _ = std::fs::create_dir_all(&path);
        if entry_for(&mounts(&self.host.roots), &path).is_some() {
            self.report.already.push(label);
            return true;
        }
        let Some(args) = mount_args(
            source,
            &self.config.credentials(),
            self.config.get("ADDITIONAL_MOUNT_OPTIONS"),
            self.addr,
        ) else {
            self.report.failed.push((label, "invalid share".into()));
            return false;
        };
        match self
            .host
            .mounts
            .mount(source, &path, Some("cifs"), args.flags, Some(&args.data))
        {
            Ok(()) => {
                log::info!("MiSTer: {source} mounted on {target}");
                self.report.mounted.push(label);
                true
            }
            Err(e) => {
                log::error!("MiSTer: {source} not mounted on {target}: {e}");
                self.report.failed.push((label, e.to_string()));
                false
            }
        }
    }

    /// `mount_bind_target`.
    fn bind(&mut self, from: &str, target: &str, label: String) {
        let path = self.host.path(target);
        let _ = std::fs::create_dir_all(&path);
        if entry_for(&mounts(&self.host.roots), &path).is_some() {
            self.report.already.push(label);
            return;
        }
        match self.host.mounts.mount(
            &path_str(&self.host.path(from)),
            &path,
            None,
            ms::BIND,
            None,
        ) {
            Ok(()) => self.report.mounted.push(label),
            Err(e) => {
                log::error!("MiSTer: {from} not bound on {target}: {e}");
                self.report.failed.push((label, e.to_string()));
            }
        }
    }

    /// `prepare_temp_mount`: the shared mount, reused when it is the same
    /// share. A stale one (another share) is unmounted first, with its bind
    /// mounts under `BASE_PATH` (the script looks for them by a source
    /// `/proc/mounts` never shows, so it leaves them).
    fn temp(&mut self, source: &str) -> bool {
        let temp = self.host.path(TEMP_MOUNT);
        let _ = std::fs::create_dir_all(&temp);
        let table = mounts(&self.host.roots);
        if let Some(e) = entry_for(&table, &temp) {
            if e.fstype == "cifs" && e.source == source {
                self.report.already.push(source.to_owned());
                return true;
            }
            log::info!("MiSTer: recovering stale {TEMP_MOUNT} mount");
            let base = format!(
                "{}/",
                path_str(&self.host.path(self.config.get("BASE_PATH")))
            );
            let temp_str = path_str(&temp);
            for b in table.iter().rev() {
                if b.source == e.source
                    && b.fstype == e.fstype
                    && b.target != temp_str
                    && b.target.starts_with(&base)
                {
                    let _ = unmount_target(self.host, Path::new(&b.target), true, |_| true);
                }
            }
            if unmount_target(self.host, &temp, true, |_| true) == Some(false) {
                self.report
                    .failed
                    .push((source.to_owned(), "stale mount busy".into()));
                return false;
            }
        }
        self.cifs(source, TEMP_MOUNT, source.to_owned())
    }

    /// The directories of `dir` (`for D in dir/*; [ -d ]`), without dot
    /// names and `SPECIAL_DIRECTORIES`, sorted.
    fn list_dirs(&self, dir: &str) -> Vec<String> {
        let special = self.config.special();
        let mut names: Vec<String> = std::fs::read_dir(self.host.path(dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && !special.contains(&n.as_str()))
            .collect();
        names.sort();
        names
    }
}

/// Resolves the server as `cifs_mount.sh` does: an address as is (with
/// `wait`, until it answers), a name by DNS then NetBIOS (with `wait`,
/// retrying each second). `wait_seconds` 0 waits without limit.
fn resolve_server(
    host: &Host<'_>,
    server: &str,
    wait: bool,
    wait_seconds: u32,
) -> Result<Ipv4Addr, CifsError> {
    let mut waited = 0u32;
    let give_up = |waited: &mut u32| {
        if wait_seconds > 0 && *waited >= wait_seconds {
            return true;
        }
        host.exec.sleep(Duration::from_secs(1));
        *waited += 1;
        false
    };
    match parse_ipv4_literal(server) {
        Some(None) => Err(CifsError::ServerNotFound(server.into())),
        Some(Some(addr)) => {
            if wait {
                while !host.mounts.reachable(addr) {
                    if give_up(&mut waited) {
                        return Err(CifsError::ServerUnreachable(server.into()));
                    }
                }
            }
            Ok(addr)
        }
        None => loop {
            if let Some(a) = host
                .mounts
                .resolve(server)
                .or_else(|| resolve_netbios(host, server))
            {
                return Ok(a);
            }
            if !wait || give_up(&mut waited) {
                return Err(CifsError::ServerNotFound(server.into()));
            }
        },
    }
}

/// `nmblookup <name>` (the image's binary), with UDP from port 137 let in
/// for the answer when the firewall is active and does not already
/// (`iptables -I`, removed after).
fn resolve_netbios(host: &Host<'_>, name: &str) -> Option<Ipv4Addr> {
    let nmblookup = host.path(NMBLOOKUP);
    if !nmblookup.is_file() {
        return None;
    }
    let rule = ["INPUT", "-p", "udp", "--sport", "137", "-j", "ACCEPT"];
    let iptables = |op: &str, rule: &[&str]| {
        let mut args = vec![op];
        args.extend_from_slice(rule);
        host.run(IPTABLES, &args).is_ok_and(|o| o.success())
    };
    let mut opened = false;
    if host.path(IPTABLES).is_file() && iptables("-L", &["-n"]) && !iptables("-C", &rule) {
        opened = iptables("-I", &rule);
    }
    let mut cmd = Cmd::new(&nmblookup, &[name]);
    cmd.capture = true;
    let out = host.exec.run(&cmd).ok();
    if opened {
        iptables("-D", &rule);
    }
    parse_nmblookup(&String::from_utf8_lossy(&out?.stdout))
}

/// Mounts the shares of `config` as `cifs_mount.sh` does (see the module
/// documentation). `boot` is the script's `--boot-start`: it waits for an
/// IPv4 address and a default route first (event-driven), waits for the
/// server, and restarts `ntpd` afterwards when `RESTART_NTP_AFTER_BOOT_MOUNT`
/// asks for it. Blocking.
pub fn mount_shares(
    host: &Host<'_>,
    config: &CifsConfig,
    boot: bool,
) -> Result<MountReport, CifsError> {
    if !config.is_configured() {
        return Err(CifsError::NotConfigured);
    }
    let mut wait_for_server = config.flag("WAIT_FOR_SERVER");
    let mut multi_interface = false;
    if boot {
        wait_for_server = true;
        // `BOOT_START_DELAY_SECONDS` is not slept: the waits below are on
        // events and cover what the delay was for
        let roots = &host.roots;
        host.mounts
            .wait_network(
                roots,
                timeout(config.seconds("NETWORK_READY_TIMEOUT_SECONDS")),
                &|s| global_ipv4_count(s) > 0,
            )
            .ok_or(CifsError::NetworkNotReady)?;
        let status = host
            .mounts
            .wait_network(
                roots,
                timeout(config.seconds("DEFAULT_ROUTE_READY_TIMEOUT_SECONDS")),
                &|s| s.gateway.is_some(),
            )
            .ok_or(CifsError::NoDefaultRoute)?;
        if global_ipv4_count(&status) > 1 {
            multi_interface = true;
            let settle = config.seconds("DUAL_INTERFACE_SETTLE_SECONDS");
            if settle > 0 {
                host.exec.sleep(Duration::from_secs(u64::from(settle)));
            }
        }
    }
    if !kernel_supports_cifs(&host.roots) {
        return Err(CifsError::NoKernelSupport);
    }
    let addr = resolve_server(
        host,
        config.server(),
        wait_for_server,
        config.seconds("SERVER_WAIT_TIMEOUT_SECONDS"),
    )?;
    let source = config.source(&addr.to_string());
    let mut m = Mounter {
        host,
        config,
        addr,
        report: MountReport::default(),
    };
    let local_dir = config.get("LOCAL_DIR");
    if local_dir == "*" || local_dir.contains('|') {
        if config.flag("SINGLE_CIFS_CONNECTION") {
            if m.temp(&source) {
                let dirs: Vec<String> = if local_dir == "*" {
                    m.list_dirs(TEMP_MOUNT)
                } else {
                    config
                        .local_dirs()
                        .iter()
                        .map(|d| (*d).to_owned())
                        .collect()
                };
                for d in dirs {
                    m.bind(&format!("{TEMP_MOUNT}/{d}"), &config.target(&d), d.clone());
                }
            }
        } else {
            let dirs: Vec<String> = if local_dir == "*" {
                m.list_dirs(config.get("BASE_PATH"))
            } else {
                config
                    .local_dirs()
                    .iter()
                    .map(|d| (*d).to_owned())
                    .collect()
            };
            for d in dirs {
                m.cifs(&format!("{source}/{d}"), &config.target(&d), d.clone());
            }
        }
    } else {
        let target = config.target(local_dir);
        m.cifs(&source, &target, Mounter::label_of(&target));
    }
    let report = m.report.finish();
    if boot && report.failed.is_empty() {
        let restart = match config.get("RESTART_NTP_AFTER_BOOT_MOUNT") {
            "true" => true,
            "auto" => multi_interface,
            _ => false,
        };
        if restart && let Err(e) = services::restart_ntpd(host, false) {
            log::warn!("MiSTer: NTP restart failed: {e}");
        }
    }
    Ok(report)
}

/// Whether `cifs_mount.sh` mounts at boot itself: its managed block (or
/// older line) in `user-startup.sh`, or its `S99cifs_mount` init service.
pub fn script_boot_mount(roots: &Roots) -> bool {
    if roots.map(INIT_SERVICE).is_file() {
        return true;
    }
    std::fs::read_to_string(roots.map(USER_STARTUP)).is_ok_and(|t| {
        t.lines().any(|l| {
            l == "# cifs_mount: BEGIN managed boot mount"
                || l.contains("# Startup cifs_mount")
                || l.contains("cifs_mount.sh --boot-start")
        })
    })
}

/// The boot mount (`MOUNT_AT_BOOT=true`): `None` when there is nothing to
/// do (not asked, or the script's own boot entry mounts them).
pub fn mount_at_boot(host: &Host<'_>) -> Option<Result<MountReport, CifsError>> {
    let (config, found) = CifsConfig::load(&host.roots);
    if !found || !config.mount_at_boot() {
        return None;
    }
    if script_boot_mount(&host.roots) {
        log::info!("MiSTer: network shares are mounted at boot by cifs_mount.sh");
        return None;
    }
    Some(mount_shares(host, &config, true))
}

// ---------------------------------------------------------------------
// Unmounting
// ---------------------------------------------------------------------

/// `unmount_path`: unmounts `target` while it is a mount `managed`
/// accepts (stacked mounts included), lazily when busy and `lazy`.
/// `None`: it was not mounted; `Some(false)`: it could not be unmounted.
fn unmount_target(
    host: &Host<'_>,
    target: &Path,
    lazy: bool,
    managed: impl Fn(&MountEntry) -> bool,
) -> Option<bool> {
    let mut unmounted = None;
    // bounded: one umount per stacked mount
    for _ in 0..16 {
        let table = mounts(&host.roots);
        let Some(e) = entry_for(&table, target) else {
            break;
        };
        if !managed(e) {
            break;
        }
        let done = host.mounts.umount(target, 0).is_ok()
            || (lazy && host.mounts.umount(target, MNT_DETACH).is_ok());
        if !done {
            log::error!("MiSTer: {} not unmounted", target.display());
            return Some(false);
        }
        unmounted = Some(true);
    }
    unmounted
}

/// Unmounts the shares of `config` as `cifs_umount.sh` does: the
/// configured `LOCAL_DIR`s (with `*`, every CIFS mount under `BASE_PATH`
/// but the special directories), last first, lazily when busy and
/// `LAZY_UNMOUNT_ON_BUSY`; then the shared mounts `/tmp/cifs_mount*`.
pub fn unmount_shares(host: &Host<'_>, config: &CifsConfig) -> MountReport {
    let lazy = config.flag("LAZY_UNMOUNT_ON_BUSY");
    let is_cifs = |e: &MountEntry| e.fstype == "cifs";
    let mut targets: Vec<PathBuf> = Vec::new();
    if config.get("LOCAL_DIR") == "*" {
        let base = format!("{}/", path_str(&host.path(config.get("BASE_PATH"))));
        let special = config.special();
        for e in mounts(&host.roots) {
            let name = e.target.rsplit('/').next().unwrap_or("");
            if e.target.starts_with(&base) && !special.contains(&name) && is_cifs(&e) {
                let p = PathBuf::from(&e.target);
                if !targets.contains(&p) {
                    targets.push(p);
                }
            }
        }
    } else {
        for d in config.local_dirs() {
            let p = host.path(&config.target(d));
            if !targets.contains(&p) {
                targets.push(p);
            }
        }
    }
    let mut report = MountReport::default();
    let mut record = |target: &Path, r: Option<bool>| {
        let label = Mounter::label_of(&path_str(target));
        match r {
            Some(true) => report.mounted.push(label),
            Some(false) => report.failed.push((label, "busy".into())),
            None => {}
        }
    };
    for t in targets.iter().rev() {
        record(t, unmount_target(host, t, lazy, is_cifs));
    }
    let temp = path_str(&host.path(TEMP_MOUNT));
    let temps: Vec<String> = mounts(&host.roots)
        .into_iter()
        .filter(|e| is_cifs(e) && e.target.starts_with(&temp))
        .map(|e| e.target)
        .collect();
    for t in temps {
        let t = PathBuf::from(t);
        record(&t, unmount_target(host, &t, lazy, is_cifs));
    }
    report.ok = report.failed.is_empty();
    report
}

/// `cifs_umount.sh --all` (`umount -a -t cifs`): every CIFS mount, last
/// first.
pub fn unmount_all(host: &Host<'_>) -> MountReport {
    let mut report = MountReport::default();
    for e in mounts(&host.roots)
        .iter()
        .rev()
        .filter(|e| e.fstype == "cifs")
    {
        let label = Mounter::label_of(&e.target);
        match host.mounts.umount(Path::new(&e.target), 0) {
            Ok(()) => report.mounted.push(label),
            Err(err) => report.failed.push((label, err.to_string())),
        }
    }
    report.ok = report.failed.is_empty();
    report
}

// ---------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------

/// What the network shares menu shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CifsStatus {
    pub config: CifsConfig,
    /// `cifs_mount.ini` exists.
    pub ini_found: bool,
    pub kernel_support: bool,
    /// Every CIFS mount (including bind mounts of one).
    pub mounts: Vec<MountEntry>,
    /// `cifs_mount.sh` mounts at boot itself ([`script_boot_mount`]).
    pub script_boot_mount: bool,
}

impl CifsStatus {
    /// Whether every configured local directory is mounted (with `*`:
    /// whether anything is mounted under `BASE_PATH`).
    pub fn mounted(&self, roots: &Roots) -> bool {
        let base = format!("{}/", path_str(&roots.map(self.config.get("BASE_PATH"))));
        if self.config.get("LOCAL_DIR") == "*" {
            return self.mounts.iter().any(|m| m.target.starts_with(&base));
        }
        let dirs = self.config.local_dirs();
        !dirs.is_empty()
            && dirs.iter().all(|d| {
                let t = path_str(&roots.map(&self.config.target(d)));
                self.mounts.iter().any(|m| m.target == t)
            })
    }
}

/// The network shares' status.
pub fn status(roots: &Roots) -> CifsStatus {
    let (config, ini_found) = CifsConfig::load(roots);
    CifsStatus {
        config,
        ini_found,
        kernel_support: kernel_supports_cifs(roots),
        mounts: mounts(roots)
            .into_iter()
            .filter(|e| e.fstype == "cifs")
            .collect(),
        script_boot_mount: script_boot_mount(roots),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::mister::system::net::{Interface, Ipv4Net, LinkKind};
    use crate::app::mister::system::services::tests::Fixture;
    use std::sync::Mutex;

    /// Fake mounts: a `/proc/self/mounts` file kept as the kernel would.
    pub(crate) struct FakeMount {
        table: Mutex<Option<PathBuf>>,
        pub calls: Mutex<Vec<String>>,
        pub names: Mutex<Vec<(String, Ipv4Addr)>>,
        pub reachable: Mutex<bool>,
        /// `None`: the network never comes up.
        pub net: Mutex<Option<NetStatus>>,
        /// Targets whose plain unmount fails with `EBUSY`.
        pub busy: Mutex<Vec<String>>,
        /// Sources whose mount fails.
        pub refuse: Mutex<Vec<String>>,
    }

    impl FakeMount {
        pub fn new() -> Self {
            Self {
                table: Mutex::new(None),
                calls: Mutex::new(Vec::new()),
                names: Mutex::new(Vec::new()),
                reachable: Mutex::new(true),
                net: Mutex::new(Some(network(1))),
                busy: Mutex::new(Vec::new()),
                refuse: Mutex::new(Vec::new()),
            }
        }

        pub fn set_table(&self, path: PathBuf) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                "/dev/root / ext4 ro,noatime,nodiratime 0 0\n\
                 /dev/mmcblk0p1 /media/fat exfat rw,noatime 0 0\n",
            )
            .unwrap();
            *self.table.lock().unwrap() = Some(path);
        }

        fn entries(&self) -> Vec<MountEntry> {
            let path = self.table.lock().unwrap().clone().unwrap();
            parse_mounts(&std::fs::read_to_string(path).unwrap())
        }

        fn store(&self, entries: &[MountEntry]) {
            let path = self.table.lock().unwrap().clone().unwrap();
            let text: String = entries
                .iter()
                .map(|e| {
                    format!(
                        "{} {} {} rw 0 0\n",
                        escape(&e.source),
                        escape(&e.target),
                        e.fstype
                    )
                })
                .collect();
            std::fs::write(path, text).unwrap();
        }
    }

    impl MountSys for FakeMount {
        fn mount(
            &self,
            source: &str,
            target: &Path,
            fstype: Option<&str>,
            flags: u64,
            data: Option<&str>,
        ) -> io::Result<()> {
            self.calls.lock().unwrap().push(format!(
                "mount {source} {} {} {flags:#x} {}",
                target.display(),
                fstype.unwrap_or("-"),
                data.unwrap_or("-")
            ));
            if self.refuse.lock().unwrap().iter().any(|s| s == source) {
                return Err(io::Error::from_raw_os_error(libc::EHOSTDOWN));
            }
            let mut entries = self.entries();
            let entry = if flags & ms::BIND != 0 {
                // a bind shows the device of the mount it comes from
                let from = entries
                    .iter()
                    .filter(|e| source.starts_with(&e.target))
                    .max_by_key(|e| e.target.len())
                    .cloned()
                    .unwrap();
                MountEntry {
                    target: path_str(target),
                    ..from
                }
            } else {
                MountEntry {
                    source: source.into(),
                    target: path_str(target),
                    fstype: fstype.unwrap().into(),
                }
            };
            entries.push(entry);
            self.store(&entries);
            Ok(())
        }

        fn umount(&self, target: &Path, flags: i32) -> io::Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("umount {} {flags}", target.display()));
            let t = path_str(target);
            if flags == 0 && self.busy.lock().unwrap().contains(&t) {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
            let mut entries = self.entries();
            let Some(i) = entries.iter().rposition(|e| e.target == t) else {
                return Err(io::Error::from_raw_os_error(libc::EINVAL));
            };
            entries.remove(i);
            self.store(&entries);
            Ok(())
        }

        fn resolve(&self, name: &str) -> Option<Ipv4Addr> {
            self.names
                .lock()
                .unwrap()
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, a)| *a)
        }

        fn reachable(&self, _: Ipv4Addr) -> bool {
            *self.reachable.lock().unwrap()
        }

        fn wait_network(
            &self,
            _: &Roots,
            _: Option<Duration>,
            ready: &dyn Fn(&NetStatus) -> bool,
        ) -> Option<NetStatus> {
            self.net.lock().unwrap().clone().filter(|s| ready(s))
        }
    }

    /// A network status with `n` connected interfaces and a gateway.
    pub(crate) fn network(n: usize) -> NetStatus {
        let iface = |name: &str, last: u8| Interface {
            name: name.into(),
            index: u32::from(last),
            kind: LinkKind::Ethernet,
            mac: None,
            operstate: Some("up".into()),
            carrier: Some(true),
            speed_mbps: None,
            ipv4: vec![Ipv4Net {
                addr: Ipv4Addr::new(192, 168, 1, last),
                prefix: 24,
            }],
        };
        NetStatus {
            hostname: Some("MiSTer".into()),
            interfaces: (0..n)
                .map(|i| iface(&format!("eth{i}"), 10 + i as u8))
                .collect(),
            gateway: Some(("eth0".into(), Ipv4Addr::new(192, 168, 1, 1))),
            dns: Vec::new(),
        }
    }

    fn fixture() -> Fixture {
        let f = Fixture::new();
        std::fs::write(
            f.roots.proc_dir.join("filesystems"),
            "nodev\tsysfs\nnodev\tcifs\n\texfat\n",
        )
        .unwrap();
        f
    }

    fn write_ini(f: &Fixture, text: &str) {
        std::fs::write(f.roots.map(INI), text).unwrap();
    }

    fn calls(f: &Fixture) -> Vec<String> {
        let base = f.dir.path().to_string_lossy().into_owned();
        f.mounts
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.replace(&base, ""))
            .collect()
    }

    #[test]
    fn ini_is_parsed_as_the_scripts_do() {
        let ini = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/mister-system/cifs_mount.ini"
        ))
        .unwrap();
        let c = CifsConfig::parse(&ini);
        assert_eq!(c.server(), "192.168.1.20");
        assert_eq!(c.get("SHARE"), "Games Share");
        assert_eq!(c.get("USERNAME"), "mister");
        assert_eq!(c.get("PASSWORD"), "p@ss, word");
        assert_eq!(c.get("DOMAIN"), "");
        assert_eq!(c.get("LOCAL_DIR"), "games|_Arcade");
        assert_eq!(c.get("ADDITIONAL_MOUNT_OPTIONS"), "vers=3.0,ro");
        assert!(c.mount_at_boot());
        // not exactly "true": false, as `[ "$X" == "true" ]`
        assert!(!c.flag("WAIT_FOR_SERVER"));
        // defaults
        assert_eq!(c.get("BASE_PATH"), "/media/fat");
        assert!(c.flag("SINGLE_CIFS_CONNECTION"));
        // not digits: the default
        assert_eq!(c.seconds("SERVER_WAIT_TIMEOUT_SECONDS"), 60);
        assert_eq!(c.seconds("NETWORK_READY_TIMEOUT_SECONDS"), 10);
        // unknown keys, comments and lines without `=` are skipped
        assert_eq!(
            CifsConfig::parse("#SERVER=x\nFOO=y\nSERVER\n"),
            CifsConfig::default()
        );
        // quotes: cut at the next same quote, CR dropped, last one wins
        let c = CifsConfig::parse("SERVER = 'a\"b' c\r\nSHARE=\"x\nSHARE=  y z  \n");
        assert_eq!(c.server(), "a\"b");
        assert_eq!(c.get("SHARE"), "y z");
    }

    #[test]
    fn ini_edits_keep_the_other_lines() {
        let text = "# my shares\nSERVER=\"old\"\nSHARE=MiSTer\nSERVER=older\n# end";
        let mut c = CifsConfig::parse(text);
        c.set("SERVER", "nas").unwrap();
        c.set("MOUNT_AT_BOOT", "true").unwrap();
        let edited = edit_ini(text, &c);
        assert_eq!(
            edited,
            "# my shares\nSERVER=\"old\"\nSHARE=MiSTer\nSERVER=\"nas\"\n# end\nMOUNT_AT_BOOT=\"true\"\n"
        );
        assert_eq!(CifsConfig::parse(&edited), c);
        assert_eq!(edit_ini(&edited, &c), edited);
        assert!(c.set("PASSWORD", "a\"b").is_err());
        assert!(c.set("USERNAME", "a,b").is_err());
        assert!(c.set("NOPE", "x").is_err());
        // a new file
        let f = fixture();
        c.save(&f.roots).unwrap();
        assert_eq!(CifsConfig::load(&f.roots), (c, true));
    }

    #[test]
    fn mount_options_are_busybox_s() {
        let a = Ipv4Addr::new(192, 168, 1, 20);
        assert_eq!(
            mount_args("//192.168.1.20/MiSTer", "sec=none", "", a),
            Some(MountArgs {
                flags: 0,
                data: "sec=none,unc=\\\\192.168.1.20\\MiSTer,ip=192.168.1.20".into()
            })
        );
        assert_eq!(
            mount_args(
                "//192.168.1.20/share/dir/sub",
                "username=u,password=p,,q",
                "ro,noatime,vers=3.0,defaults,_netdev,ip=10.0.0.1",
                a
            ),
            Some(MountArgs {
                flags: ms::RDONLY | ms::NOATIME,
                data: "username=u,password=p,,q,vers=3.0,ip=10.0.0.1,\
                       unc=\\\\192.168.1.20\\share,prefixpath=dir/sub"
                    .into()
            })
        );
        assert_eq!(mount_args("//host", "sec=none", "", a), None);
        assert_eq!(mount_args("///share", "sec=none", "", a), None);
        assert_eq!(mount_args("//host/", "sec=none", "", a), None);
        assert_eq!(mount_args("/dev/sda1", "sec=none", "", a), None);
        assert_eq!(
            mount_args("//h/s", "sec=none", "ro,rw", a).unwrap().flags,
            0
        );
    }

    #[test]
    fn credentials_and_sources() {
        let mut c = CifsConfig::default();
        assert_eq!(c.credentials(), "sec=none");
        c.set("USERNAME", "me").unwrap();
        c.set("PASSWORD", "a,b").unwrap();
        assert_eq!(c.credentials(), "username=me,password=a,,b");
        c.set("DOMAIN", "WORK").unwrap();
        assert_eq!(c.credentials(), "username=me,password=a,,b,domain=WORK");
        assert_eq!(c.source("1.2.3.4"), "//1.2.3.4/MiSTer");
        c.set("SHARE_DIRECTORY", "retro/mister").unwrap();
        assert_eq!(c.source("1.2.3.4"), "//1.2.3.4/MiSTer/retro/mister");
    }

    #[test]
    fn literals_and_nmblookup_output() {
        assert_eq!(
            parse_ipv4_literal("192.168.1.2"),
            Some(Some(Ipv4Addr::new(192, 168, 1, 2)))
        );
        assert_eq!(
            parse_ipv4_literal("010.0.0.1"),
            Some(Some(Ipv4Addr::new(10, 0, 0, 1)))
        );
        assert_eq!(parse_ipv4_literal("999.0.0.1"), Some(None));
        assert_eq!(parse_ipv4_literal("nas"), None);
        assert_eq!(parse_ipv4_literal("1.2.3"), None);
        assert_eq!(parse_ipv4_literal("1.2.3.4.5"), None);
        let out = "querying NAS on 192.168.1.255\n192.168.1.30 NAS<00>\n";
        assert_eq!(parse_nmblookup(out), Some(Ipv4Addr::new(192, 168, 1, 30)));
        assert_eq!(
            parse_nmblookup("name_query failed to find name NAS\n"),
            None
        );
    }

    #[test]
    fn mount_table_escapes() {
        let t = "//nas/a\\040b /media/fat/System\\040Volume\\040Information cifs rw 0 0\nbad\n";
        let m = parse_mounts(t);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].source, "//nas/a b");
        assert_eq!(m[0].target, "/media/fat/System Volume Information");
        assert_eq!(escape("a b\\"), "a\\040b\\134");
        assert_eq!(unescape("x\\04"), "x\\04");
    }

    #[test]
    fn single_share_mount_and_unmount() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=nas\nUSERNAME=me\nPASSWORD=pw\n");
        f.mounts
            .names
            .lock()
            .unwrap()
            .push(("nas".into(), Ipv4Addr::new(192, 168, 1, 20)));
        let (c, _) = CifsConfig::load(&f.roots);
        let r = mount_shares(&h, &c, false).unwrap();
        assert_eq!(r.mounted, ["cifs"]);
        assert!(r.ok);
        assert_eq!(
            calls(&f),
            ["mount //192.168.1.20/MiSTer /media/fat/cifs cifs 0x0 \
              username=me,password=pw,unc=\\\\192.168.1.20\\MiSTer,ip=192.168.1.20"]
        );
        assert!(f.roots.map("/media/fat/cifs").is_dir());
        let st = status(&f.roots);
        assert!(st.mounted(&f.roots) && st.ini_found && st.kernel_support);
        assert_eq!(st.mounts.len(), 1);
        // a second time: already mounted
        let r = mount_shares(&h, &c, false).unwrap();
        assert_eq!(r.already, ["cifs"]);
        assert!(r.ok);
        // unmount
        let r = unmount_shares(&h, &c);
        assert_eq!(r.mounted, ["cifs"]);
        assert!(!status(&f.roots).mounted(&f.roots));
        // nothing left: nothing done
        assert_eq!(
            unmount_shares(&h, &c),
            MountReport {
                ok: true,
                ..MountReport::default()
            }
        );
    }

    #[test]
    fn errors_before_any_mount() {
        let f = fixture();
        let h = f.host();
        let c = CifsConfig::default();
        assert!(matches!(
            mount_shares(&h, &c, false),
            Err(CifsError::NotConfigured)
        ));
        let mut c = CifsConfig::default();
        c.set("SERVER", "nas").unwrap();
        // DNS and NetBIOS fail
        assert!(matches!(
            mount_shares(&h, &c, false),
            Err(CifsError::ServerNotFound(_))
        ));
        assert_eq!(
            f.exec.programs(),
            [
                "iptables -L -n",
                "iptables -C INPUT -p udp --sport 137 -j ACCEPT",
                "nmblookup nas"
            ]
        );
        std::fs::write(f.roots.proc_dir.join("filesystems"), "nodev\tsysfs\n").unwrap();
        assert!(matches!(
            mount_shares(&h, &c, false),
            Err(CifsError::NoKernelSupport)
        ));
        assert!(f.mounts.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn netbios_fallback_opens_the_firewall_for_the_answer() {
        let f = fixture();
        let h = f.host();
        // `iptables -C` fails: the rule is not there yet
        struct Exec<'a>(&'a crate::app::mister::system::services::tests::FakeExec);
        impl services::Exec for Exec<'_> {
            fn run(&self, cmd: &Cmd) -> io::Result<services::Output> {
                let mut out = self.0.run(cmd)?;
                if cmd.args.first().is_some_and(|a| a == "-C") {
                    out.status = Some(1);
                }
                Ok(out)
            }
            fn signal(&self, pid: u32, sig: i32) -> io::Result<()> {
                self.0.signal(pid, sig)
            }
            fn sleep(&self, d: Duration) {
                self.0.sleep(d)
            }
        }
        f.exec.stdout.lock().unwrap().push((
            "nmblookup".into(),
            b"querying NAS on 192.168.1.255\n192.168.1.30 NAS<00>\n".to_vec(),
        ));
        let exec = Exec(&f.exec);
        let h2 = Host { exec: &exec, ..h };
        assert_eq!(
            resolve_server(&h2, "NAS", false, 60).unwrap(),
            Ipv4Addr::new(192, 168, 1, 30)
        );
        assert_eq!(
            f.exec.programs(),
            [
                "iptables -L -n",
                "iptables -C INPUT -p udp --sport 137 -j ACCEPT",
                "iptables -I INPUT -p udp --sport 137 -j ACCEPT",
                "nmblookup NAS",
                "iptables -D INPUT -p udp --sport 137 -j ACCEPT"
            ]
        );
    }

    #[test]
    fn waiting_for_a_server_is_bounded() {
        let f = fixture();
        let h = f.host();
        *f.mounts.reachable.lock().unwrap() = false;
        assert!(matches!(
            resolve_server(&h, "10.0.0.5", true, 3),
            Err(CifsError::ServerUnreachable(_))
        ));
        assert_eq!(*f.exec.slept.lock().unwrap(), Duration::from_secs(3));
        // without waiting, an address is used as is
        assert_eq!(
            resolve_server(&h, "10.0.0.5", false, 3).unwrap(),
            Ipv4Addr::new(10, 0, 0, 5)
        );
        assert!(matches!(
            resolve_server(&h, "300.0.0.5", false, 3),
            Err(CifsError::ServerNotFound(_))
        ));
    }

    #[test]
    fn several_directories_share_one_connection() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\nLOCAL_DIR=games||_Arcade\n");
        let (c, _) = CifsConfig::load(&f.roots);
        let r = mount_shares(&h, &c, false).unwrap();
        assert_eq!(r.mounted, ["//192.168.1.20/MiSTer", "games", "_Arcade"]);
        let calls = calls(&f);
        assert_eq!(calls.len(), 3);
        assert!(
            calls[0].starts_with("mount //192.168.1.20/MiSTer /tmp/cifs_mount cifs 0x0 sec=none,")
        );
        assert_eq!(
            calls[1],
            "mount /tmp/cifs_mount/games /media/fat/games - 0x1000 -"
        );
        assert_eq!(
            calls[2],
            "mount /tmp/cifs_mount/_Arcade /media/fat/_Arcade - 0x1000 -"
        );
        assert!(status(&f.roots).mounted(&f.roots));

        // unmount: the binds (last first), then the shared mount
        let r = unmount_shares(&h, &c);
        assert_eq!(r.mounted, ["_Arcade", "games", "cifs_mount"]);
        assert!(status(&f.roots).mounts.is_empty());
    }

    #[test]
    fn star_lists_the_share_without_special_directories() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\nLOCAL_DIR=*\n");
        let (c, _) = CifsConfig::load(&f.roots);
        // the share's content, as it will show once mounted
        for d in [
            "games",
            "config",
            "linux",
            ".hidden",
            "_Arcade",
            "System Volume Information",
        ] {
            std::fs::create_dir_all(f.roots.map(TEMP_MOUNT).join(d)).unwrap();
        }
        std::fs::write(f.roots.map(TEMP_MOUNT).join("file"), "").unwrap();
        let r = mount_shares(&h, &c, false).unwrap();
        assert_eq!(r.mounted, ["//192.168.1.20/MiSTer", "_Arcade", "games"]);
        let r = unmount_shares(&h, &c);
        assert_eq!(r.mounted, ["games", "_Arcade", "cifs_mount"]);
    }

    #[test]
    fn star_without_single_connection_mounts_each_local_directory() {
        let f = fixture();
        let h = f.host();
        write_ini(
            &f,
            "SERVER=192.168.1.20\nLOCAL_DIR=*\nSINGLE_CIFS_CONNECTION=false\n",
        );
        for d in ["games", "config", "saves"] {
            std::fs::create_dir_all(f.roots.map("/media/fat").join(d)).unwrap();
        }
        let (c, _) = CifsConfig::load(&f.roots);
        let r = mount_shares(&h, &c, false).unwrap();
        // the fixture's own directories (linux, Scripts) are local ones too
        assert_eq!(r.mounted, ["Scripts", "games", "saves"]);
        assert!(
            calls(&f)[1].starts_with("mount //192.168.1.20/MiSTer/games /media/fat/games cifs")
        );
        assert!(calls(&f)[1].contains("prefixpath=games"));
    }

    #[test]
    fn a_stale_shared_mount_is_replaced_with_its_binds() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\nLOCAL_DIR=games|saves\n");
        let (c, _) = CifsConfig::load(&f.roots);
        mount_shares(&h, &c, false).unwrap();
        // the share changes
        write_ini(&f, "SERVER=192.168.1.21\nLOCAL_DIR=games|saves\n");
        let (c, _) = CifsConfig::load(&f.roots);
        let r = mount_shares(&h, &c, false).unwrap();
        assert_eq!(r.mounted, ["//192.168.1.21/MiSTer", "games", "saves"]);
        let m = status(&f.roots).mounts;
        assert_eq!(m.len(), 3);
        assert!(m.iter().all(|e| e.source == "//192.168.1.21/MiSTer"));
    }

    #[test]
    fn busy_mounts_are_detached_when_allowed() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\n");
        let (mut c, _) = CifsConfig::load(&f.roots);
        mount_shares(&h, &c, false).unwrap();
        let target = path_str(&f.roots.map("/media/fat/cifs"));
        f.mounts.busy.lock().unwrap().push(target.clone());
        c.set("LAZY_UNMOUNT_ON_BUSY", "false").unwrap();
        let r = unmount_shares(&h, &c);
        assert_eq!(r.failed.len(), 1);
        assert!(!r.ok);
        c.set("LAZY_UNMOUNT_ON_BUSY", "true").unwrap();
        let r = unmount_shares(&h, &c);
        assert_eq!(r.mounted, ["cifs"]);
        assert!(calls(&f).last().unwrap().ends_with(" 2"));
    }

    #[test]
    fn failed_mounts_are_reported() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\n");
        f.mounts
            .refuse
            .lock()
            .unwrap()
            .push("//192.168.1.20/MiSTer".into());
        let (c, _) = CifsConfig::load(&f.roots);
        let r = mount_shares(&h, &c, false).unwrap();
        assert!(!r.ok);
        assert_eq!(r.failed[0].0, "cifs");
    }

    #[test]
    fn boot_mount_waits_for_the_network() {
        let f = fixture();
        let h = f.host();
        // not asked
        assert!(mount_at_boot(&h).is_none());
        write_ini(&f, "SERVER=192.168.1.20\nMOUNT_AT_BOOT=true\n");
        // network never ready
        *f.mounts.net.lock().unwrap() = None;
        assert!(matches!(
            mount_at_boot(&h),
            Some(Err(CifsError::NetworkNotReady))
        ));
        // no default route
        let mut n = network(1);
        n.gateway = None;
        *f.mounts.net.lock().unwrap() = Some(n);
        assert!(matches!(
            mount_at_boot(&h),
            Some(Err(CifsError::NoDefaultRoute))
        ));
        // ready: WAIT_FOR_SERVER is forced on at boot
        *f.mounts.net.lock().unwrap() = Some(network(1));
        *f.mounts.reachable.lock().unwrap() = true;
        let r = mount_at_boot(&h).unwrap().unwrap();
        assert!(r.ok);
        // the script mounts at boot itself: MiSTerStation leaves it
        mounts_cleanup(&f);
        std::fs::write(
            f.roots.map(USER_STARTUP),
            "#!/bin/sh\n\n# cifs_mount: BEGIN managed boot mount\n\
             [ -e \"/media/fat/Scripts/cifs_mount.sh\" ] && \"/media/fat/Scripts/cifs_mount.sh\" --boot-start &\n\
             # cifs_mount: END managed boot mount\n",
        )
        .unwrap();
        assert!(script_boot_mount(&f.roots));
        assert!(mount_at_boot(&h).is_none());
    }

    fn mounts_cleanup(f: &Fixture) {
        let (c, _) = CifsConfig::load(&f.roots);
        unmount_shares(&f.host(), &c);
    }

    #[test]
    fn boot_mount_with_two_interfaces_settles_and_restarts_ntp() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\nMOUNT_AT_BOOT=true\n");
        let pid = f.exec.add_process("ntpd", 1);
        let r = mount_at_boot(&h).unwrap().unwrap();
        assert!(r.ok);
        // `auto` and a single interface: no settle, ntpd left alone
        assert!(f.roots.proc_dir.join(pid.to_string()).exists());
        assert_eq!(*f.exec.slept.lock().unwrap(), Duration::ZERO);
        // two interfaces: 5 s to settle, then ntpd restarted
        mounts_cleanup(&f);
        *f.mounts.net.lock().unwrap() = Some(network(2));
        mount_at_boot(&h).unwrap().unwrap();
        assert_eq!(*f.exec.slept.lock().unwrap(), Duration::from_secs(5));
        assert!(!f.roots.proc_dir.join(pid.to_string()).exists());
        assert_eq!(f.exec.programs(), ["ntpd -g -p /var/run/ntpd.pid"]);
        // `false`: never
        mounts_cleanup(&f);
        write_ini(
            &f,
            "SERVER=192.168.1.20\nMOUNT_AT_BOOT=true\nRESTART_NTP_AFTER_BOOT_MOUNT=false\n",
        );
        mount_at_boot(&h).unwrap().unwrap();
        assert_eq!(f.exec.programs().len(), 1);
    }

    #[test]
    fn unmount_all_takes_every_cifs_mount() {
        let f = fixture();
        let h = f.host();
        write_ini(&f, "SERVER=192.168.1.20\nLOCAL_DIR=a|b\n");
        let (c, _) = CifsConfig::load(&f.roots);
        mount_shares(&h, &c, false).unwrap();
        let r = unmount_all(&h);
        assert_eq!(r.mounted, ["b", "a", "cifs_mount"]);
        assert!(status(&f.roots).mounts.is_empty());
    }
}
