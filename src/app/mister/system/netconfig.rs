//! Static IP, DNS and hostname of MiSTer Linux (wave 5 of the system
//! integration, network part).
//!
//! MiSTer Linux runs dhcpcd 9.4.0 in master mode on every interface with
//! `/etc/dhcpcd.conf`; the hostname is `/etc/hostname` (applied by
//! `hostname -F` at boot, sent to the DHCP server by dhcpcd's `hostname`
//! option) and `/etc/hosts` maps it to `127.0.1.1`. `/` is a read-only
//! ext4 image that every Linux update replaces, so each change is written
//! twice:
//!
//! * to `/etc`, inside a [`RootGuard`] (temporary read-write remount of
//!   `/`, see `root_rw.rs`), with the strict atomic writer;
//! * to `/media/fat/linux/<name>` (exFAT), from where Downloader's Linux
//!   updater copies `hostname`, `hosts` and `dhcpcd.conf` back into the
//!   new image (`FILE_Linux_user_files`).
//!
//! Then dhcpcd is told to reload: `SIGHUP` ("reload config and rebind" in
//! dhcpcd 9.4.0) to the pid in `/var/run/dhcpcd/pid` (dhcpcd's own pid
//! file in master mode; the `-p /var/run/dhcpcd.pid` of `S41dhcpcd` is
//! only `start-stop-daemon`'s and is never written).
//!
//! Everything here is blocking (a remount, two `fsync`ed writes on the SD
//! card: about 10 to 100 ms, estimate) and runs on the network menu's
//! worker, never on the GUI thread. Nothing runs until the user applies a
//! change; reading the current settings is one read of `dhcpcd.conf`
//! (1.4 KB) or of `hostname`.
//!
//! The system calls (remount, signals, `sethostname`, running a daemon
//! binary) go through [`SystemOps`] so the tests run on fake roots;
//! [`RealSystem`] is the real thing. `wpa.rs` uses the same trait to start
//! `wpa_supplicant`.

use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use super::atomic::write_atomic;
use super::net::Ipv4Net;
use super::root_rw::{self, MountOps, RootRw, RootRwManager};
use super::{Roots, read_line, read_small};

/// dhcpcd's configuration (`S41dhcpcd`: `dhcpcd -f /etc/dhcpcd.conf`).
pub const DHCPCD_CONF: &str = "/etc/dhcpcd.conf";
/// dhcpcd 9.4.0's pid file in master mode (`PIDFILE` with an empty
/// interface name, `RUNDIR` `/var/run/dhcpcd`).
pub const DHCPCD_PID: &str = "/var/run/dhcpcd/pid";
/// The hostname read at boot.
pub const HOSTNAME: &str = "/etc/hostname";
/// The hosts file (`127.0.1.1 MiSTer`).
pub const HOSTS: &str = "/etc/hosts";
/// Directory of the copies Downloader restores after a Linux update,
/// relative to `/media/fat`.
pub const LINUX_DIR: &str = "linux";
/// The `127.0.1.1` entry of `/etc/hosts` naming the machine.
const HOSTS_SELF: &str = "127.0.1.1";
/// Name servers a resolver uses (`MAXNS` of glibc and musl).
pub const MAX_DNS: usize = 3;
/// Longest hostname (`HOST_NAME_MAX`, one DNS label).
pub const HOSTNAME_MAX: usize = 63;

/// An invalid value or a failed write.
#[derive(Debug)]
pub enum ConfigError {
    /// The value does not fit the file's grammar or the network; the text
    /// says why (English, for logs; menus show their own strings).
    Invalid(&'static str),
    /// A file is missing or could not be written, or `/` could not be made
    /// writable. Nothing was changed in `/etc`.
    Io(io::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Invalid(why) => write!(f, "invalid value: {why}"),
            ConfigError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<io::Error> for ConfigError {
    fn from(e: io::Error) -> Self {
        ConfigError::Io(e)
    }
}

// ---------------------------------------------------------------------------
// System calls
// ---------------------------------------------------------------------------

/// Write access to `/`, released explicitly to see a failed read-only
/// remount (dropping it releases it too).
pub trait RootGuard {
    /// Releases the access; an error means `/` stays read-write.
    fn release(self: Box<Self>) -> io::Result<()>;
}

impl<O: MountOps> RootGuard for RootRw<'_, O> {
    fn release(self: Box<Self>) -> io::Result<()> {
        RootRw::release(*self)
    }
}

/// The system calls of the network writers, replaceable in tests.
pub trait SystemOps: Send + Sync {
    /// Makes `/` writable until the guard is released.
    fn root_rw(&self) -> io::Result<Box<dyn RootGuard + '_>>;
    /// `kill(2)`.
    fn kill(&self, pid: i32, signal: i32) -> io::Result<()>;
    /// Sends `SIGTERM` to `pid` and waits up to `timeout_ms` for it to
    /// exit; `Ok(false)` when it is still running.
    fn terminate(&self, pid: i32, timeout_ms: i32) -> io::Result<bool>;
    /// `sethostname(2)`.
    fn set_hostname(&self, name: &str) -> io::Result<()>;
    /// Runs a daemon binary (never a shell: no word splitting, no
    /// expansion) with closed standard streams and waits for it to
    /// return. Daemons are started with their own fork option (`-B`), so
    /// this returns once they are initialized.
    fn run(&self, program: &Path, args: &[String]) -> io::Result<ExitStatus>;
}

/// The real system calls.
pub struct RealSystem;

impl SystemOps for RealSystem {
    fn root_rw(&self) -> io::Result<Box<dyn RootGuard + '_>> {
        Ok(Box::new(root_rw::acquire_root()?))
    }

    fn kill(&self, pid: i32, signal: i32) -> io::Result<()> {
        // SAFETY: plain system call.
        if unsafe { libc::kill(pid, signal) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn terminate(&self, pid: i32, timeout_ms: i32) -> io::Result<bool> {
        // a pidfd becomes readable when the process exits: no polling
        // SAFETY: plain system call; the result is checked.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            let e = io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(libc::ESRCH) => Ok(true),
                // kernels before 5.3 (and some emulators): wait by probing
                Some(libc::ENOSYS) => terminate_by_probing(self, pid, timeout_ms),
                _ => Err(e),
            };
        }
        // SAFETY: `fd` is a new descriptor owned by nobody else.
        let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        self.kill(pid, libc::SIGTERM)?;
        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            // SAFETY: one valid pollfd.
            let r = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            return Ok(r > 0);
        }
    }

    fn set_hostname(&self, name: &str) -> io::Result<()> {
        // SAFETY: `name` is valid for `name.len()` bytes.
        if unsafe { libc::sethostname(name.as_ptr().cast(), name.len()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn run(&self, program: &Path, args: &[String]) -> io::Result<ExitStatus> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
    }
}

/// [`SystemOps::terminate`] without `pidfd_open(2)`: `SIGTERM`, then
/// `kill(pid, 0)` every 50 ms until the process is gone or the time is
/// up (bounded; MiSTer's 6.18 kernel has pidfds).
fn terminate_by_probing(ops: &RealSystem, pid: i32, timeout_ms: i32) -> io::Result<bool> {
    const STEP_MS: i32 = 50;
    let gone = |e: &io::Error| e.raw_os_error() == Some(libc::ESRCH);
    match ops.kill(pid, libc::SIGTERM) {
        Err(e) if gone(&e) => return Ok(true),
        Err(e) => return Err(e),
        Ok(()) => {}
    }
    let mut waited = 0;
    while waited < timeout_ms {
        std::thread::sleep(std::time::Duration::from_millis(STEP_MS as u64));
        waited += STEP_MS;
        if let Err(e) = ops.kill(pid, 0) {
            return Ok(gone(&e));
        }
    }
    Ok(false)
}

/// [`SystemOps::root_rw`] for a [`RootRwManager`] of a test mount.
pub fn manager_guard<O: MountOps>(
    manager: &RootRwManager<O>,
) -> io::Result<Box<dyn RootGuard + '_>> {
    Ok(Box::new(manager.acquire()?))
}

/// A pid file's pid (first line), when positive.
pub fn read_pid(path: &Path) -> Option<i32> {
    read_line(path)?.trim().parse().ok().filter(|&p| p > 0)
}

/// The command name of a process (`/proc/<pid>/comm`).
pub fn process_name(roots: &Roots, pid: i32) -> Option<String> {
    read_line(&roots.proc_dir.join(pid.to_string()).join("comm"))
}

/// The pid in `pid_file` when it names a live process called `name` (a
/// stale pid file may name an unrelated process).
pub fn daemon_pid(roots: &Roots, pid_file: &str, name: &str) -> Option<i32> {
    read_pid(&roots.map(pid_file)).filter(|&pid| process_name(roots, pid).as_deref() == Some(name))
}

/// Sends dhcpcd `SIGHUP`: reload `dhcpcd.conf` and rebind every
/// interface (static addresses, DNS and the announced hostname follow).
/// `false` when dhcpcd is not running.
pub fn reload_dhcpcd(roots: &Roots, ops: &dyn SystemOps) -> bool {
    let Some(pid) = daemon_pid(roots, DHCPCD_PID, "dhcpcd") else {
        log::warn!("MiSTer: dhcpcd is not running, nothing to reload");
        return false;
    };
    match ops.kill(pid, libc::SIGHUP) {
        Ok(()) => {
            log::info!("MiSTer: dhcpcd (pid {pid}) reloading");
            true
        }
        Err(e) => {
            log::error!("MiSTer: cannot signal dhcpcd (pid {pid}): {e}");
            false
        }
    }
}

// ---------------------------------------------------------------------------
// dhcpcd.conf
// ---------------------------------------------------------------------------

/// The IPv4 configuration of one interface in `dhcpcd.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IpSettings {
    /// `static ip_address=`: the static address and prefix; `None` means
    /// DHCP.
    pub address: Option<Ipv4Net>,
    /// `static routers=` (the first router).
    pub gateway: Option<Ipv4Addr>,
    /// `static domain_name_servers=`: name servers replacing the DHCP
    /// server's (works with DHCP too); empty means the DHCP server's.
    pub dns: Vec<Ipv4Addr>,
}

/// An address a host can use (not unspecified, `0.0.0.0/8`, loopback,
/// multicast or broadcast).
fn is_unicast(a: Ipv4Addr) -> bool {
    !(a.octets()[0] == 0 || a.is_loopback() || a.is_multicast() || a.is_broadcast())
        && a.octets()[0] < 240
}

fn mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix))
    }
}

impl IpSettings {
    /// Checks the values: unicast addresses, a prefix of 1 to 32, an
    /// address that is not its subnet's network or broadcast address, a
    /// gateway inside the subnet, at most [`MAX_DNS`] name servers.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if let Some(net) = self.address {
            if !(1..=32).contains(&net.prefix) {
                return Err(ConfigError::Invalid("prefix length must be 1 to 32"));
            }
            if !is_unicast(net.addr) {
                return Err(ConfigError::Invalid("not a host address"));
            }
            let m = mask(net.prefix);
            let a = u32::from(net.addr);
            if net.prefix <= 30 && (a & !m == 0 || a & !m == !m) {
                return Err(ConfigError::Invalid(
                    "the address is the subnet's network or broadcast address",
                ));
            }
            if let Some(gw) = self.gateway
                && net.prefix < 32
                && (u32::from(gw) & m != a & m || gw == net.addr)
            {
                return Err(ConfigError::Invalid("the gateway is not in the subnet"));
            }
        }
        if let Some(gw) = self.gateway
            && !is_unicast(gw)
        {
            return Err(ConfigError::Invalid("not a gateway address"));
        }
        if self.dns.len() > MAX_DNS {
            return Err(ConfigError::Invalid("at most 3 name servers"));
        }
        if self.dns.iter().any(|&d| !is_unicast(d)) {
            return Err(ConfigError::Invalid("not a name server address"));
        }
        Ok(())
    }

    /// Whether this is plain DHCP (nothing to write).
    pub fn is_dhcp_default(&self) -> bool {
        self.address.is_none() && self.gateway.is_none() && self.dns.is_empty()
    }

    /// The `static` lines, in this order.
    fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(net) = self.address {
            out.push(format!("static ip_address={}/{}", net.addr, net.prefix));
        }
        if let Some(gw) = self.gateway {
            out.push(format!("static routers={gw}"));
        }
        if !self.dns.is_empty() {
            let list: Vec<String> = self.dns.iter().map(Ipv4Addr::to_string).collect();
            out.push(format!("static domain_name_servers={}", list.join(" ")));
        }
        out
    }
}

/// Whether `name` is an interface name dhcpcd and the kernel accept
/// (`IFNAMSIZ - 1` characters, no space, `/` or `#`).
pub fn valid_interface(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// The classful prefix dhcpcd gives an `ip_address` without `/len`
/// (`inet_ntocidr(ipv4_getnetmask(addr))`).
fn classful_prefix(a: Ipv4Addr) -> u8 {
    match a.octets()[0] {
        0..=127 => 8,
        128..=191 => 16,
        _ => 24,
    }
}

/// `a.b.c.d/len` or `a.b.c.d`.
fn parse_net(value: &str) -> Option<Ipv4Net> {
    match value.split_once('/') {
        Some((a, p)) => {
            let prefix: u8 = p.parse().ok().filter(|&p| p <= 32)?;
            Some(Ipv4Net {
                addr: a.parse().ok()?,
                prefix,
            })
        }
        None => {
            let addr: Ipv4Addr = value.parse().ok()?;
            Some(Ipv4Net {
                addr,
                prefix: classful_prefix(addr),
            })
        }
    }
}

/// The keywords starting a block in `dhcpcd.conf`: options after them
/// apply only to that interface, SSID or profile.
const BLOCK_KEYWORDS: [&str; 3] = ["interface", "ssid", "profile"];

/// The `static` options this module writes.
const MANAGED_STATIC: [&str; 3] = ["ip_address", "routers", "domain_name_servers"];

/// The first word of a line and the rest (trimmed); `None` for blank and
/// comment lines.
fn words(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    Some(match t.split_once(char::is_whitespace) {
        Some((k, rest)) => (k, rest.trim()),
        None => (t, ""),
    })
}

/// `static <name>=<value>` of a line.
fn static_option(line: &str) -> Option<(&str, &str)> {
    match words(line)? {
        ("static", rest) => rest.split_once('='),
        _ => None,
    }
}

/// `dhcpcd.conf`, edited line by line: everything this module does not
/// manage (comments, other options, other interfaces) is kept as is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DhcpcdConf {
    lines: Vec<String>,
    final_newline: bool,
}

impl DhcpcdConf {
    pub fn parse(text: &str) -> Self {
        Self {
            lines: text.lines().map(str::to_owned).collect(),
            final_newline: text.is_empty() || text.ends_with('\n'),
        }
    }

    /// The text, ending with a newline when the original did.
    pub fn text(&self) -> String {
        let mut s = self.lines.join("\n");
        if self.final_newline && !self.lines.is_empty() {
            s.push('\n');
        }
        s
    }

    /// The `[start, end)` line ranges of the `interface <iface>` blocks
    /// (header included); a block ends at the next block keyword.
    fn blocks(&self, iface: &str) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut open: Option<usize> = None;
        for (i, line) in self.lines.iter().enumerate() {
            if let Some((k, arg)) = words(line)
                && BLOCK_KEYWORDS.contains(&k)
            {
                if let Some(start) = open.take() {
                    out.push((start, i));
                }
                if k == "interface" && arg == iface {
                    open = Some(i);
                }
            }
        }
        if let Some(start) = open {
            out.push((start, self.lines.len()));
        }
        out
    }

    /// The settings of `iface`; later lines override earlier ones, as
    /// dhcpcd reads them.
    pub fn ip_settings(&self, iface: &str) -> IpSettings {
        let mut s = IpSettings::default();
        for (start, end) in self.blocks(iface) {
            for line in &self.lines[start + 1..end] {
                let Some((name, value)) = static_option(line) else {
                    continue;
                };
                let value = value.trim();
                match name.trim() {
                    "ip_address" => s.address = parse_net(value),
                    "routers" => {
                        s.gateway = value.split_whitespace().next().and_then(|v| v.parse().ok())
                    }
                    "domain_name_servers" => {
                        s.dns = value
                            .split_whitespace()
                            .filter_map(|v| v.parse().ok())
                            .collect()
                    }
                    _ => {}
                }
            }
        }
        s
    }

    /// Replaces the settings of `iface`: the managed `static` lines are
    /// removed from its blocks and the new ones put right after the first
    /// block's header; a new block is appended at the end when there is
    /// none (options after a block keyword belong to that block). A block
    /// left empty is removed with the blank lines it leaves at the end of
    /// the file, so going back to DHCP restores the original text.
    pub fn set_ip_settings(&mut self, iface: &str, settings: &IpSettings) {
        // remove the managed lines, last block first so indices hold
        let blocks = self.blocks(iface);
        for &(start, end) in blocks.iter().rev() {
            for i in (start + 1..end).rev() {
                if let Some((name, _)) = static_option(&self.lines[i])
                    && MANAGED_STATIC.contains(&name.trim())
                {
                    self.lines.remove(i);
                }
            }
        }
        let new_lines = settings.lines();
        let blocks = self.blocks(iface);
        if let Some(&(start, _)) = blocks.first() {
            if !new_lines.is_empty() {
                self.lines.splice(start + 1..start + 1, new_lines);
                return;
            }
        } else {
            if !new_lines.is_empty() {
                if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    self.lines.push(String::new());
                }
                self.lines.push(format!("interface {iface}"));
                self.lines.extend(new_lines);
                self.final_newline = true;
            }
            return;
        }
        // nothing to write: drop the blocks now empty
        for &(start, end) in blocks.iter().rev() {
            if self.lines[start + 1..end]
                .iter()
                .all(|l| l.trim().is_empty())
            {
                self.lines.drain(start..end);
            }
        }
        while self.lines.last().is_some_and(|l| l.trim().is_empty()) {
            self.lines.pop();
        }
    }

    /// Whether any interface has a static address.
    pub fn has_static_address(&self) -> bool {
        self.lines
            .iter()
            .any(|l| static_option(l).is_some_and(|(name, _)| name.trim() == "ip_address"))
    }
}

// ---------------------------------------------------------------------------
// Hostname and hosts
// ---------------------------------------------------------------------------

/// Checks a hostname: 1 to [`HOSTNAME_MAX`] characters among letters,
/// digits and `-`, starting with a letter, not ending with `-`. (Samba
/// uses it as the NetBIOS name, which keeps 15 characters; the menus
/// should warn above that.)
pub fn validate_hostname(name: &str) -> Result<(), ConfigError> {
    if name.is_empty() || name.len() > HOSTNAME_MAX {
        return Err(ConfigError::Invalid("a hostname has 1 to 63 characters"));
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(ConfigError::Invalid(
            "a hostname has only letters, digits and '-'",
        ));
    }
    if !name.as_bytes()[0].is_ascii_alphabetic() || name.ends_with('-') {
        return Err(ConfigError::Invalid(
            "a hostname starts with a letter and does not end with '-'",
        ));
    }
    Ok(())
}

/// `/etc/hosts` with `127.0.1.1` naming `new`: on the first `127.0.1.1`
/// line, `new` comes first and `old` is dropped (other aliases and a
/// trailing comment are kept); without such a line, one is appended.
pub fn update_hosts(text: &str, old: Option<&str>, new: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let pos = lines.iter().position(|l| {
        let data = l.split('#').next().unwrap_or("");
        data.split_whitespace().next() == Some(HOSTS_SELF)
    });
    let mut entry = format!("{HOSTS_SELF}\t{new}");
    if let Some(i) = pos {
        let (data, comment) = match lines[i].split_once('#') {
            Some((d, c)) => (d.to_owned(), Some(c.to_owned())),
            None => (lines[i].clone(), None),
        };
        for alias in data.split_whitespace().skip(1) {
            let same = |n: &str| alias.eq_ignore_ascii_case(n);
            if !same(new) && !old.is_some_and(same) {
                entry.push(' ');
                entry.push_str(alias);
            }
        }
        if let Some(c) = comment {
            entry.push_str(" #");
            entry.push_str(&c);
        }
        lines[i] = entry;
    } else {
        lines.push(entry);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// The configured hostname (`/etc/hostname`), else the running one.
pub fn current_hostname(roots: &Roots) -> Option<String> {
    read_line(&roots.map(HOSTNAME))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| read_line(&roots.proc_dir.join("sys/kernel/hostname")))
}

// ---------------------------------------------------------------------------
// Applying
// ---------------------------------------------------------------------------

/// What [`apply_ip_settings`] and [`apply_hostname`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Whether `/etc` was rewritten (`false`: it already had these
    /// values).
    pub changed: bool,
    /// Whether the `/media/fat/linux/` copies were written, so the change
    /// survives a Linux update.
    pub persisted_for_updates: bool,
    /// The read-only remount failed (most likely `EBUSY`): `/` stays
    /// read-write until the next boot.
    pub root_left_writable: bool,
    /// Whether dhcpcd was told to reload.
    pub dhcpcd_reloaded: bool,
}

/// The copy of `/etc/<name>` Downloader restores after a Linux update.
pub fn linux_copy(roots: &Roots, name: &str) -> PathBuf {
    roots.media_fat.join(LINUX_DIR).join(name)
}

/// Writes `files` (absolute `/etc` paths and contents) inside one read-write
/// window of `/`, then their `/media/fat/linux/` copies.
fn write_etc(
    roots: &Roots,
    ops: &dyn SystemOps,
    files: &[(&str, &str)],
    applied: &mut Applied,
) -> Result<(), ConfigError> {
    let guard = ops.root_rw()?;
    for (path, data) in files {
        if let Err(e) = write_atomic(&roots.map(path), data.as_bytes(), None) {
            log::error!("MiSTer: cannot write {path}: {e}");
            if guard.release().is_err() {
                applied.root_left_writable = true;
            }
            return Err(e.into());
        }
    }
    if guard.release().is_err() {
        applied.root_left_writable = true;
    }
    applied.changed = true;
    applied.persisted_for_updates = true;
    for (path, data) in files {
        let name = Path::new(path).file_name().unwrap_or_default();
        let copy = roots.media_fat.join(LINUX_DIR).join(name);
        if let Err(e) = write_atomic(&copy, data.as_bytes(), None) {
            log::error!("MiSTer: cannot write {}: {e}", copy.display());
            applied.persisted_for_updates = false;
        }
    }
    Ok(())
}

/// Reads `/etc/dhcpcd.conf`.
pub fn read_dhcpcd_conf(roots: &Roots) -> io::Result<String> {
    std::fs::read_to_string(roots.map(DHCPCD_CONF))
}

/// The settings of `iface` in `/etc/dhcpcd.conf` (DHCP when the file
/// cannot be read).
pub fn read_ip_settings(roots: &Roots, iface: &str) -> IpSettings {
    read_dhcpcd_conf(roots)
        .map(|t| DhcpcdConf::parse(&t).ip_settings(iface))
        .unwrap_or_default()
}

/// The result of [`apply_ip_settings`]: what was done, and the previous
/// `dhcpcd.conf`, which [`restore_dhcpcd_conf`] puts back (a wrong static
/// address cuts the network: the menu offers to revert).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpApplied {
    pub applied: Applied,
    pub previous: String,
}

/// Sets `iface`'s IPv4 configuration (static address or DHCP, gateway,
/// name servers) in `/etc/dhcpcd.conf` and its copy, then reloads dhcpcd.
/// The file is re-read just before the write (a script may have changed
/// it); nothing is written when the values are already there.
pub fn apply_ip_settings(
    roots: &Roots,
    ops: &dyn SystemOps,
    iface: &str,
    settings: &IpSettings,
) -> Result<IpApplied, ConfigError> {
    if !valid_interface(iface) {
        return Err(ConfigError::Invalid("not an interface name"));
    }
    settings.validate()?;
    let previous = read_dhcpcd_conf(roots)?;
    let mut conf = DhcpcdConf::parse(&previous);
    conf.set_ip_settings(iface, settings);
    let text = conf.text();
    let mut applied = Applied::default();
    if text != previous {
        write_etc(roots, ops, &[(DHCPCD_CONF, &text)], &mut applied)?;
        log::info!("MiSTer: IPv4 settings of {iface} written");
        applied.dhcpcd_reloaded = reload_dhcpcd(roots, ops);
    }
    Ok(IpApplied { applied, previous })
}

/// Puts back a `dhcpcd.conf` returned by [`apply_ip_settings`] and
/// reloads dhcpcd.
pub fn restore_dhcpcd_conf(
    roots: &Roots,
    ops: &dyn SystemOps,
    previous: &str,
) -> Result<Applied, ConfigError> {
    let mut applied = Applied::default();
    write_etc(roots, ops, &[(DHCPCD_CONF, previous)], &mut applied)?;
    applied.dhcpcd_reloaded = reload_dhcpcd(roots, ops);
    Ok(applied)
}

/// Renames the machine: `/etc/hostname`, the `127.0.1.1` line of
/// `/etc/hosts` and their copies, then `sethostname(2)` (live) and a
/// dhcpcd reload so the DHCP server learns the new name.
pub fn apply_hostname(
    roots: &Roots,
    ops: &dyn SystemOps,
    name: &str,
) -> Result<Applied, ConfigError> {
    validate_hostname(name)?;
    let old = current_hostname(roots);
    let hostname = format!("{name}\n");
    let hosts_old = read_small(&roots.map(HOSTS)).unwrap_or_default();
    let hosts = update_hosts(&hosts_old, old.as_deref(), name);
    let mut applied = Applied::default();
    let hostname_old = read_small(&roots.map(HOSTNAME)).unwrap_or_default();
    if hostname_old != hostname || hosts_old != hosts {
        write_etc(
            roots,
            ops,
            &[(HOSTNAME, &hostname), (HOSTS, &hosts)],
            &mut applied,
        )?;
        log::info!("MiSTer: hostname set to {name}");
    }
    let running = read_line(&roots.proc_dir.join("sys/kernel/hostname"));
    if running.as_deref() != Some(name) {
        if let Err(e) = ops.set_hostname(name) {
            log::error!("MiSTer: sethostname failed: {e}");
            return Err(e.into());
        }
        applied.changed = true;
    }
    if applied.changed {
        applied.dhcpcd_reloaded = reload_dhcpcd(roots, ops);
    }
    Ok(applied)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::process::ExitStatusExt;
    use std::sync::Mutex;

    /// A mount whose flags start read-only and that records the calls.
    pub struct FakeMount {
        flags: Mutex<u64>,
        busy: bool,
    }

    impl MountOps for FakeMount {
        fn mount_flags(&self, _: &Path) -> io::Result<u64> {
            Ok(*self.flags.lock().unwrap())
        }
        fn remount(&self, _: &Path, flags: u64) -> io::Result<()> {
            if self.busy && flags & 1 != 0 {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
            *self.flags.lock().unwrap() = flags & 1;
            Ok(())
        }
        fn sync(&self) {}
    }

    /// Fake system calls: `/` is a [`FakeMount`]; `kill`, `sethostname`
    /// and `run` are recorded; `run` calls `on_run`.
    pub struct FakeOps {
        pub mount: RootRwManager<FakeMount>,
        pub calls: Mutex<Vec<String>>,
        #[allow(clippy::type_complexity)]
        pub on_run: Mutex<Option<Box<dyn FnMut(&Path, &[String]) -> i32 + Send>>>,
    }

    impl FakeOps {
        pub fn new() -> Self {
            Self::with_busy(false)
        }

        pub fn with_busy(busy: bool) -> Self {
            Self {
                mount: RootRwManager::new(
                    "/",
                    FakeMount {
                        flags: Mutex::new(1),
                        busy,
                    },
                ),
                calls: Mutex::new(Vec::new()),
                on_run: Mutex::new(None),
            }
        }

        pub fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }

        fn record(&self, s: String) {
            self.calls.lock().unwrap().push(s);
        }

        /// Whether `/` is read-only now.
        pub fn root_released(&self) -> bool {
            self.mount.users() == 0
        }
    }

    impl SystemOps for FakeOps {
        fn root_rw(&self) -> io::Result<Box<dyn RootGuard + '_>> {
            self.record("root_rw".into());
            manager_guard(&self.mount)
        }
        fn kill(&self, pid: i32, signal: i32) -> io::Result<()> {
            self.record(format!("kill {pid} {signal}"));
            Ok(())
        }
        fn terminate(&self, pid: i32, _: i32) -> io::Result<bool> {
            self.record(format!("terminate {pid}"));
            Ok(true)
        }
        fn set_hostname(&self, name: &str) -> io::Result<()> {
            self.record(format!("sethostname {name}"));
            Ok(())
        }
        fn run(&self, program: &Path, args: &[String]) -> io::Result<ExitStatus> {
            self.record(format!("run {} {}", program.display(), args.join(" ")));
            let code = match self.on_run.lock().unwrap().as_mut() {
                Some(f) => f(program, args),
                None => 0,
            };
            Ok(ExitStatus::from_raw(code << 8))
        }
    }

    fn fixture(name: &str) -> String {
        fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/mister-system")
                .join(name),
        )
        .unwrap()
    }

    /// A MiSTer root with the release's network files, dhcpcd running as
    /// pid 321.
    fn fake_root(base: &Path) -> Roots {
        let r = Roots::under(base);
        fs::create_dir_all(r.map("/etc")).unwrap();
        fs::create_dir_all(r.map("/var/run/dhcpcd")).unwrap();
        fs::create_dir_all(r.proc_dir.join("321")).unwrap();
        fs::create_dir_all(r.proc_dir.join("sys/kernel")).unwrap();
        fs::create_dir_all(r.media_fat.join(LINUX_DIR)).unwrap();
        fs::write(r.map(DHCPCD_CONF), fixture("dhcpcd.conf")).unwrap();
        fs::write(r.map(HOSTNAME), fixture("hostname")).unwrap();
        fs::write(r.map(HOSTS), fixture("hosts")).unwrap();
        fs::write(r.map(DHCPCD_PID), "321\n").unwrap();
        fs::write(r.proc_dir.join("321/comm"), "dhcpcd\n").unwrap();
        fs::write(r.proc_dir.join("sys/kernel/hostname"), "MiSTer\n").unwrap();
        r
    }

    fn net(a: &str, p: u8) -> Ipv4Net {
        Ipv4Net {
            addr: a.parse().unwrap(),
            prefix: p,
        }
    }

    fn static_eth() -> IpSettings {
        IpSettings {
            address: Some(net("192.168.1.20", 24)),
            gateway: Some("192.168.1.1".parse().unwrap()),
            dns: vec!["192.168.1.1".parse().unwrap(), "9.9.9.9".parse().unwrap()],
        }
    }

    #[test]
    fn the_release_file_is_dhcp_everywhere() {
        let conf = DhcpcdConf::parse(&fixture("dhcpcd.conf"));
        assert_eq!(conf.ip_settings("eth0"), IpSettings::default());
        assert_eq!(conf.ip_settings("wlan0"), IpSettings::default());
        assert!(!conf.has_static_address());
        assert_eq!(conf.text(), fixture("dhcpcd.conf"));
    }

    #[test]
    fn static_settings_are_appended_then_removed_without_a_trace() {
        let original = fixture("dhcpcd.conf");
        let mut conf = DhcpcdConf::parse(&original);
        conf.set_ip_settings("eth0", &static_eth());
        let text = conf.text();
        assert!(text.starts_with(&original));
        assert_eq!(
            &text[original.len()..],
            "\ninterface eth0\nstatic ip_address=192.168.1.20/24\nstatic routers=192.168.1.1\nstatic domain_name_servers=192.168.1.1 9.9.9.9\n"
        );
        let reparsed = DhcpcdConf::parse(&text);
        assert_eq!(reparsed.ip_settings("eth0"), static_eth());
        assert_eq!(reparsed.ip_settings("wlan0"), IpSettings::default());
        assert!(reparsed.has_static_address());
        // DNS only on Wi-Fi, after the Ethernet block
        let mut conf = reparsed;
        let dns_only = IpSettings {
            dns: vec!["1.1.1.1".parse().unwrap()],
            ..IpSettings::default()
        };
        conf.set_ip_settings("wlan0", &dns_only);
        assert_eq!(conf.ip_settings("wlan0"), dns_only);
        assert_eq!(conf.ip_settings("eth0"), static_eth());
        // back to DHCP on both: the original text
        conf.set_ip_settings("eth0", &IpSettings::default());
        conf.set_ip_settings("wlan0", &IpSettings::default());
        assert_eq!(conf.text(), original);
    }

    #[test]
    fn user_lines_in_a_block_are_kept() {
        let text = "hostname\n\ninterface eth0\n# mine\nmetric 100\nstatic ip_address=10.0.0.5\nstatic routers=10.0.0.1 10.0.0.2\n\nssid home\nstatic ip_address=192.168.0.9/24\n";
        let mut conf = DhcpcdConf::parse(text);
        // classful prefix, first router; the ssid block is not eth0's
        assert_eq!(
            conf.ip_settings("eth0"),
            IpSettings {
                address: Some(net("10.0.0.5", 8)),
                gateway: Some("10.0.0.1".parse().unwrap()),
                dns: vec![],
            }
        );
        conf.set_ip_settings("eth0", &IpSettings::default());
        assert_eq!(
            conf.text(),
            "hostname\n\ninterface eth0\n# mine\nmetric 100\n\nssid home\nstatic ip_address=192.168.0.9/24\n"
        );
        conf.set_ip_settings("eth0", &static_eth());
        assert!(
            conf.text()
                .starts_with("hostname\n\ninterface eth0\nstatic ip_address=192.168.1.20/24\n")
        );
        // a file without final newline gets one only when a block is added
        let mut conf = DhcpcdConf::parse("hostname");
        assert_eq!(conf.text(), "hostname");
        conf.set_ip_settings("eth0", &static_eth());
        assert!(conf.text().ends_with("9.9.9.9\n"));
    }

    #[test]
    fn settings_are_validated() {
        assert!(static_eth().validate().is_ok());
        assert!(IpSettings::default().validate().is_ok());
        let bad = |s: IpSettings| s.validate().is_err();
        assert!(bad(IpSettings {
            address: Some(net("192.168.1.0", 24)),
            ..IpSettings::default()
        }));
        assert!(bad(IpSettings {
            address: Some(net("192.168.1.255", 24)),
            ..IpSettings::default()
        }));
        assert!(bad(IpSettings {
            address: Some(net("192.168.1.2", 0)),
            ..IpSettings::default()
        }));
        assert!(bad(IpSettings {
            address: Some(net("224.0.0.1", 24)),
            ..IpSettings::default()
        }));
        assert!(bad(IpSettings {
            address: Some(net("127.0.0.2", 8)),
            ..IpSettings::default()
        }));
        assert!(bad(IpSettings {
            gateway: Some("10.0.0.1".parse().unwrap()),
            ..static_eth()
        }));
        assert!(bad(IpSettings {
            gateway: Some("192.168.1.20".parse().unwrap()),
            ..static_eth()
        }));
        assert!(bad(IpSettings {
            dns: vec!["0.0.0.0".parse().unwrap()],
            ..IpSettings::default()
        }));
        assert!(bad(IpSettings {
            dns: vec!["1.1.1.1".parse().unwrap(); 4],
            ..IpSettings::default()
        }));
        // /31 and /32 have no network or broadcast address
        assert!(
            IpSettings {
                address: Some(net("10.0.0.0", 31)),
                ..IpSettings::default()
            }
            .validate()
            .is_ok()
        );
        assert!(valid_interface("eth0"));
        assert!(valid_interface("wlan0"));
        assert!(!valid_interface("eth 0"));
        assert!(!valid_interface(""));
        assert!(!valid_interface("averyveryverylong0"));
    }

    #[test]
    fn hostnames_are_validated() {
        assert!(validate_hostname("MiSTer").is_ok());
        assert!(validate_hostname("mister-2").is_ok());
        assert!(validate_hostname(&"a".repeat(63)).is_ok());
        assert!(validate_hostname(&"a".repeat(64)).is_err());
        assert!(validate_hostname("").is_err());
        assert!(validate_hostname("2mister").is_err());
        assert!(validate_hostname("-mister").is_err());
        assert!(validate_hostname("mister-").is_err());
        assert!(validate_hostname("mis ter").is_err());
        assert!(validate_hostname("mister.local").is_err());
        assert!(validate_hostname("mistér").is_err());
    }

    #[test]
    fn hosts_keeps_other_entries() {
        let hosts = fixture("hosts");
        assert_eq!(
            update_hosts(&hosts, Some("MiSTer"), "arcade"),
            "127.0.0.1\tlocalhost\n127.0.1.1\tarcade\n"
        );
        assert_eq!(
            update_hosts(
                "127.0.1.1 MiSTer mister.lan # me\n10.0.0.2 nas\n",
                Some("mister"),
                "arcade"
            ),
            "127.0.1.1\tarcade mister.lan # me\n10.0.0.2 nas\n"
        );
        assert_eq!(
            update_hosts("127.0.0.1 localhost", None, "arcade"),
            "127.0.0.1 localhost\n127.0.1.1\tarcade\n"
        );
    }

    #[test]
    fn applying_a_static_address_writes_etc_and_the_copy_then_reloads() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        let ops = FakeOps::new();
        let out = apply_ip_settings(&r, &ops, "eth0", &static_eth()).unwrap();
        assert!(out.applied.changed);
        assert!(out.applied.persisted_for_updates);
        assert!(out.applied.dhcpcd_reloaded);
        assert!(!out.applied.root_left_writable);
        assert_eq!(out.previous, fixture("dhcpcd.conf"));
        let etc = fs::read_to_string(r.map(DHCPCD_CONF)).unwrap();
        assert_eq!(
            fs::read_to_string(linux_copy(&r, "dhcpcd.conf")).unwrap(),
            etc
        );
        assert_eq!(read_ip_settings(&r, "eth0"), static_eth());
        assert_eq!(
            ops.calls(),
            vec!["root_rw".to_owned(), format!("kill 321 {}", libc::SIGHUP)]
        );
        assert!(ops.root_released());
        // same values again: nothing written, no reload
        let again = apply_ip_settings(&r, &FakeOps::new(), "eth0", &static_eth()).unwrap();
        assert_eq!(again.applied, Applied::default());
        // revert
        let ops = FakeOps::new();
        let back = restore_dhcpcd_conf(&r, &ops, &out.previous).unwrap();
        assert!(back.changed && back.dhcpcd_reloaded);
        assert_eq!(
            fs::read_to_string(r.map(DHCPCD_CONF)).unwrap(),
            fixture("dhcpcd.conf")
        );
    }

    #[test]
    fn invalid_values_change_nothing() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        let ops = FakeOps::new();
        let bad = IpSettings {
            address: Some(net("192.168.1.0", 24)),
            ..IpSettings::default()
        };
        assert!(matches!(
            apply_ip_settings(&r, &ops, "eth0", &bad),
            Err(ConfigError::Invalid(_))
        ));
        assert!(apply_ip_settings(&r, &ops, "eth0;x", &static_eth()).is_err());
        assert!(apply_hostname(&r, &ops, "bad name").is_err());
        assert!(ops.calls().is_empty());
        assert!(!linux_copy(&r, "dhcpcd.conf").exists());
    }

    #[test]
    fn a_stale_dhcpcd_pid_is_not_signalled() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        fs::write(r.proc_dir.join("321/comm"), "sshd\n").unwrap();
        let ops = FakeOps::new();
        let out = apply_ip_settings(&r, &ops, "wlan0", &static_eth()).unwrap();
        assert!(out.applied.changed && !out.applied.dhcpcd_reloaded);
        assert_eq!(ops.calls(), vec!["root_rw".to_owned()]);
    }

    #[test]
    fn a_busy_root_is_reported() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        let ops = FakeOps::with_busy(true);
        let out = apply_ip_settings(&r, &ops, "eth0", &static_eth()).unwrap();
        assert!(out.applied.changed && out.applied.root_left_writable);
    }

    #[test]
    fn renaming_the_machine() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        let ops = FakeOps::new();
        assert_eq!(current_hostname(&r).as_deref(), Some("MiSTer"));
        let out = apply_hostname(&r, &ops, "arcade").unwrap();
        assert!(out.changed && out.persisted_for_updates && out.dhcpcd_reloaded);
        assert_eq!(fs::read_to_string(r.map(HOSTNAME)).unwrap(), "arcade\n");
        assert_eq!(
            fs::read_to_string(r.map(HOSTS)).unwrap(),
            "127.0.0.1\tlocalhost\n127.0.1.1\tarcade\n"
        );
        assert_eq!(
            fs::read_to_string(linux_copy(&r, "hostname")).unwrap(),
            "arcade\n"
        );
        assert_eq!(
            fs::read_to_string(linux_copy(&r, "hosts")).unwrap(),
            fs::read_to_string(r.map(HOSTS)).unwrap()
        );
        assert_eq!(
            ops.calls(),
            vec![
                "root_rw".to_owned(),
                "sethostname arcade".to_owned(),
                format!("kill 321 {}", libc::SIGHUP)
            ]
        );
        assert_eq!(current_hostname(&r).as_deref(), Some("arcade"));
    }

    #[test]
    fn a_missing_copy_directory_is_reported() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        fs::remove_dir(r.media_fat.join(LINUX_DIR)).unwrap();
        let out = apply_hostname(&r, &FakeOps::new(), "arcade").unwrap();
        assert!(out.changed && !out.persisted_for_updates);
    }

    #[test]
    fn pid_files() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_root(t.path());
        assert_eq!(daemon_pid(&r, DHCPCD_PID, "dhcpcd"), Some(321));
        assert_eq!(daemon_pid(&r, DHCPCD_PID, "wpa_supplicant"), None);
        fs::write(r.map(DHCPCD_PID), "-1\n").unwrap();
        assert_eq!(daemon_pid(&r, DHCPCD_PID, "dhcpcd"), None);
        assert_eq!(daemon_pid(&r, "/run/none.pid", "dhcpcd"), None);
    }

    #[test]
    fn real_terminate_of_a_gone_process() {
        // pid_max is at most 2^22: this pid cannot exist
        assert!(RealSystem.terminate(0x7FFF_FFF0, 10).unwrap());
    }
}
