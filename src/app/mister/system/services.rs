//! The network services of MiSTer Linux (not part of ES): SSH, FTP and
//! Samba, on or off at boot and started or stopped now, plus the NTP
//! servers of `ntpd`.
//!
//! MiSTer turns them on and off with `ssh_on.sh`/`ssh_off.sh`,
//! `ftp_on.sh`/`ftp_off.sh` and `samba_on.sh`/`samba_off.sh` (Scripts_MiSTer).
//! The same conventions are kept, so those scripts, `security_fixes.sh`
//! and `firewall_on.sh` keep agreeing with MiSTerStation:
//!
//! * on at boot means the init script is named `S50sshd`, `S50proftpd`,
//!   `S91smb` (`rcS` runs `S??*`); off means `_S50sshd`... The scripts
//!   rename them on the read-only root, so does [`set_enabled_at_boot`]
//!   (through [`RootWriter`]).
//! * Samba also needs `/media/fat/linux/samba.sh` (`S91smb` exits without
//!   it, and runs it to set the Samba password); off renames it to
//!   `_samba.sh`.
//! * when the firewall is configured (`/media/fat/linux/iptables.up.rules`),
//!   the service's `--dport` lines are commented or uncommented and the
//!   rules are loaded again when the firewall hook exists.
//!
//! "Now" never goes through a script either: [`start`] and [`stop`] do
//! what the init scripts do, running the daemons' own binaries
//! (`/usr/sbin/sshd`, `/usr/sbin/proftpd`, `smbd -D`, `nmbd -D`,
//! `smbpasswd`) and signalling the processes found in `/proc`.
//!
//! Disabling SSH can lock a user out of a box without a keyboard: it needs
//! a confirmation ([`needs_confirmation`]); without it the call fails
//! with [`ServiceError::ConfirmationRequired`].
//!
//! Every function here blocks (process start, `/proc` scan, root remount):
//! menus call them on a worker or through [`Job`], never on the GUI
//! thread. Nothing runs, is read or is kept while no menu calls them.
//!
//! The environment is injectable ([`Host`]: the [`Roots`], a [`RootWriter`]
//! and an [`Exec`]), so the tests run on fake trees with fake processes.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::cifs::{MountSys, SysMount};
use super::root_rw::{self, MountOps, RootRw, RootRwManager};
use super::worker::Waker;
use super::{Roots, atomic, persist, security};

// ---------------------------------------------------------------------
// Environment
// ---------------------------------------------------------------------

/// A held write access to the root file system; see [`RootWriter`].
pub trait RootGuard {
    /// Releases it: the root is remounted read-only when it was before
    /// and no other guard holds it. An error means it stayed read-write.
    fn release(self: Box<Self>) -> io::Result<()>;
}

impl<O: MountOps> RootGuard for RootRw<'_, O> {
    fn release(self: Box<Self>) -> io::Result<()> {
        RootRw::release(*self)
    }
}

/// Write access to the read-only root (`/` is `linux/linux.img`) for the
/// time of a change: [`SystemRoot`] (the shared, reference-counted
/// [`root_rw::acquire_root`]) or a [`RootRwManager`] in tests.
pub trait RootWriter: Sync {
    fn writable(&self) -> io::Result<Box<dyn RootGuard + '_>>;
}

impl<O: MountOps> RootWriter for RootRwManager<O> {
    fn writable(&self) -> io::Result<Box<dyn RootGuard + '_>> {
        Ok(Box::new(self.acquire()?))
    }
}

/// The real root file system.
pub struct SystemRoot;

impl RootWriter for SystemRoot {
    fn writable(&self) -> io::Result<Box<dyn RootGuard + '_>> {
        Ok(Box::new(root_rw::acquire_root()?))
    }
}

/// A program MiSTerStation runs: always a binary given by its absolute
/// path, never a shell or a script, so no value is ever interpreted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cmd {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Written to its standard input (`smbpasswd -s`, `iptables-restore`);
    /// `None`: `/dev/null`.
    pub stdin: Option<Vec<u8>>,
    /// The file creation mask (`umask 077` of `S50sshd`); `None`: 022, as
    /// init scripts get it.
    pub umask: Option<u32>,
    /// Keep its standard output (`nmblookup`); else `/dev/null`.
    pub capture: bool,
}

impl Cmd {
    pub fn new(program: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            ..Self::default()
        }
    }
}

/// What a [`Cmd`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// Exit code; `None` when it was killed by a signal.
    pub status: Option<i32>,
    /// Standard output when [`Cmd::capture`] was set.
    pub stdout: Vec<u8>,
}

impl Output {
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }
}

/// Processes and time, replaceable in tests.
pub trait Exec: Sync {
    /// Runs `cmd` and waits for it (daemons fork and their first process
    /// exits).
    fn run(&self, cmd: &Cmd) -> io::Result<Output>;
    /// `kill(pid, signal)`.
    fn signal(&self, pid: u32, signal: i32) -> io::Result<()>;
    /// Sleeps (the bounded waits of a stop or of a boot mount).
    fn sleep(&self, duration: Duration);
}

/// `PATH` of BusyBox `init`, which starts the init scripts at boot.
const INIT_PATH: &str = "/sbin:/usr/sbin:/bin:/usr/bin";

/// The real processes. Programs run in a session of their own (`setsid`),
/// from `/`, with init's `PATH` and no other environment, and inherit
/// no file descriptor besides the standard ones, so a daemon started from
/// MiSTerStation outlives it and holds none of its files.
pub struct SystemExec;

impl Exec for SystemExec {
    fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        use std::io::Write;
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let mut command = Command::new(&cmd.program);
        command
            .args(&cmd.args)
            .env_clear()
            .env("PATH", INIT_PATH)
            .current_dir("/")
            .stdin(if cmd.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if cmd.capture {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::null());
        let umask = cmd.umask.unwrap_or(0o022) as libc::mode_t;
        // SAFETY: sysconf is called here, in the parent.
        let open_max = match unsafe { libc::sysconf(libc::_SC_OPEN_MAX) } {
            n if n > 0 => n.min(65_536) as i32,
            _ => 1024,
        };
        // SAFETY: the closure only makes async-signal-safe system calls.
        unsafe {
            command.pre_exec(move || {
                libc::setsid();
                libc::umask(umask);
                cloexec_from(3, open_max);
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        if let (Some(data), Some(mut stdin)) = (&cmd.stdin, child.stdin.take()) {
            // a refused write (the program exited) shows in its status
            let _ = stdin.write_all(data);
        }
        let out = child.wait_with_output()?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
        })
    }

    fn signal(&self, pid: u32, signal: i32) -> io::Result<()> {
        let pid =
            libc::pid_t::try_from(pid).map_err(|_| io::Error::from_raw_os_error(libc::ESRCH))?;
        // SAFETY: plain system call.
        if unsafe { libc::kill(pid, signal) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Marks every descriptor from `first` close-on-exec (in a forked child):
/// `close_range(CLOSE_RANGE_CLOEXEC)` (Linux 5.11), else one `fcntl` per
/// descriptor. The standard library's own exec-error pipe is already
/// close-on-exec, so nothing it needs is closed.
fn cloexec_from(first: i32, open_max: i32) {
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
    // SAFETY: async-signal-safe system calls on descriptor numbers.
    unsafe {
        if libc::syscall(
            libc::SYS_close_range,
            first as libc::c_uint,
            libc::c_uint::MAX,
            CLOSE_RANGE_CLOEXEC,
        ) == 0
        {
            return;
        }
        for fd in first..open_max {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

/// Where and with what the system changes are made.
pub struct Host<'a> {
    pub roots: Roots,
    pub root: &'a dyn RootWriter,
    pub exec: &'a dyn Exec,
    /// `mount(2)`, `umount2(2)` and name resolution for the network shares.
    pub mounts: &'a dyn MountSys,
}

impl Host<'static> {
    /// The real system.
    pub fn system() -> Self {
        Host {
            roots: Roots::system(),
            root: &SystemRoot,
            exec: &SystemExec,
            mounts: &SysMount,
        }
    }
}

impl Host<'_> {
    /// A path of the real layout in these roots.
    pub fn path(&self, absolute: &str) -> PathBuf {
        self.roots.map(absolute)
    }

    /// Runs `f` with the root file system writable. A failed read-only
    /// remount afterwards is logged (the root stays read-write until the
    /// next guard or reboot), not reported as a failure of `f`.
    pub fn with_root<R>(&self, f: impl FnOnce() -> io::Result<R>) -> io::Result<R> {
        let guard = self.root.writable()?;
        let result = f();
        if let Err(e) = guard.release() {
            log::warn!("MiSTer: root file system left read-write: {e}");
        }
        result
    }

    /// Runs `program` (an absolute path of the real layout) with `args`.
    pub fn run(&self, program: &str, args: &[&str]) -> io::Result<Output> {
        self.exec.run(&Cmd::new(self.path(program), args))
    }
}

/// Errors of the service and security changes.
#[derive(Debug)]
pub enum ServiceError {
    /// The change can lock the user out: ask first, then call again with
    /// `confirmed`.
    ConfirmationRequired,
    /// A file this needs is missing (init script, binary, configuration).
    Missing(PathBuf),
    /// A value refused before anything was written.
    Invalid(String),
    /// A program failed.
    Failed {
        program: PathBuf,
        status: Option<i32>,
    },
    Io(io::Error),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConfirmationRequired => f.write_str("confirmation required"),
            Self::Missing(p) => write!(f, "{} not found", p.display()),
            Self::Invalid(why) => f.write_str(why),
            Self::Failed { program, status } => match status {
                Some(code) => write!(f, "{} failed with status {code}", program.display()),
                None => write!(f, "{} was killed", program.display()),
            },
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ServiceError {}

impl From<io::Error> for ServiceError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, ServiceError>;

/// Fails unless `output` is a success.
pub(crate) fn check(program: &Path, output: &Output) -> Result<()> {
    if output.success() {
        Ok(())
    } else {
        Err(ServiceError::Failed {
            program: program.to_path_buf(),
            status: output.status,
        })
    }
}

// ---------------------------------------------------------------------
// Background jobs
// ---------------------------------------------------------------------

/// Stack of a [`Job`] thread: process starts and name resolution (musl's
/// resolver keeps its packets on the stack) need more than a worker's.
pub const JOB_STACK_SIZE: usize = 128 * 1024;

/// A one-shot blocking operation (a service start, a host key generation,
/// a share mount) run on a thread of its own. The menu keeps the handle
/// and calls [`take`](Self::take) in `update()`. Dropping the handle does
/// not wait: the operation runs to its end (a `mount(2)` on an unreachable
/// server cannot be interrupted) and its result is dropped, so popping a
/// menu never blocks the GUI.
pub struct Job<T> {
    slot: Arc<Mutex<Option<T>>>,
    done: Arc<AtomicBool>,
}

impl<T: Send + 'static> Job<T> {
    /// Runs `f` on thread `misterstation-<name>`; `waker` is called once
    /// its result is ready.
    pub fn spawn<F>(name: &str, waker: Option<Waker>, f: F) -> io::Result<Self>
    where
        F: FnOnce() -> T + Send + 'static,
    {
        let slot = Arc::new(Mutex::new(None));
        let done = Arc::new(AtomicBool::new(false));
        let (s, d) = (Arc::clone(&slot), Arc::clone(&done));
        std::thread::Builder::new()
            .name(format!("misterstation-{name}"))
            .stack_size(JOB_STACK_SIZE)
            .spawn(move || {
                let value = f();
                *s.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
                d.store(true, Ordering::Release);
                if let Some(w) = waker {
                    w();
                }
            })?;
        Ok(Self { slot, done })
    }

    /// The result, once (`None` while running and after it was taken).
    pub fn take(&self) -> Option<T> {
        self.slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Whether the operation has ended.
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------

/// A process, from `/proc/<pid>/stat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub ppid: u32,
    /// `comm` (the executable name, 15 bytes at most).
    pub comm: String,
}

/// Parses `/proc/<pid>/stat`: `pid (comm) state ppid ...`; `comm` may hold
/// spaces and parentheses, so it ends at the last `)`.
pub fn parse_stat(stat: &str) -> Option<Process> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close < open {
        return None;
    }
    let pid = stat[..open].trim().parse().ok()?;
    let comm = stat[open + 1..close].to_owned();
    let mut rest = stat[close + 1..].split_ascii_whitespace();
    let _state = rest.next()?;
    let ppid = rest.next()?.parse().ok()?;
    Some(Process { pid, ppid, comm })
}

/// The processes whose `comm` is one of `names`, by pid.
///
/// Performance (wave 6, I): each process's `comm` (`/proc/<pid>/comm`, at
/// most 64 bytes, read once into a stack buffer: open, read, close) is
/// read first, and `stat` (about 250 bytes, which the kernel builds from
/// many fields, read through `read_to_string`: open, `statx`, four reads,
/// close) only for the processes whose name matches, for their parent. Both
/// files show the same name (`proc_task_name` without escaping), so the
/// result is the one of reading every `stat`: 3 system calls per process
/// instead of 7 (about 100 processes on MiSTer: 300 instead of 700, and
/// no allocation per process).
pub fn processes_named(roots: &Roots, names: &[&str]) -> Vec<Process> {
    let mut found = Vec::new();
    for_each_process(roots, |pid_dir, comm| {
        if !names.contains(&comm) {
            return false;
        }
        if let Ok(stat) = std::fs::read_to_string(pid_dir.join("stat"))
            && let Some(p) = parse_stat(&stat)
            && names.contains(&p.comm.as_str())
        {
            found.push(p);
        }
        false
    });
    found.sort_by_key(|p| p.pid);
    found
}

/// Whether a process whose `comm` is one of `names` runs (reads only
/// `comm`, and stops at the first one found).
pub fn any_process_named(roots: &Roots, names: &[&str]) -> bool {
    let mut any = false;
    for_each_process(roots, |_, comm| {
        any = names.contains(&comm);
        any
    });
    any
}

/// Calls `f(/proc/<pid>, comm)` for each process (in `/proc` order) until
/// it returns true. `comm` is `/proc/<pid>/comm` without its newline;
/// processes gone meanwhile are skipped.
fn for_each_process(roots: &Roots, mut f: impl FnMut(&Path, &str) -> bool) {
    let Ok(dir) = std::fs::read_dir(&roots.proc_dir) else {
        return;
    };
    let mut path = roots.proc_dir.clone();
    let mut buf = [0u8; 80];
    for entry in dir.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        path.push(pid);
        path.push("comm");
        let comm = read_comm(&path, &mut buf);
        path.pop();
        let stop = comm.is_some_and(|comm| f(&path, comm));
        path.pop();
        if stop {
            return;
        }
    }
}

/// `/proc/<pid>/comm` without its newline, read in one `read(2)` into
/// `buf` (the kernel writes at most 64 bytes).
pub fn read_comm<'a>(path: &Path, buf: &'a mut [u8]) -> Option<&'a str> {
    use std::io::Read;
    let n = std::fs::File::open(path).ok()?.read(buf).ok()?;
    if n == 0 || n == buf.len() {
        return None;
    }
    let line = &buf[..n];
    std::str::from_utf8(line.strip_suffix(b"\n").unwrap_or(line)).ok()
}

/// How long a stop waits for the daemons to exit.
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
const STOP_POLL: Duration = Duration::from_millis(50);

/// Sends `signal` to `pids`, then waits (bounded) until they are gone.
fn terminate(host: &Host<'_>, pids: &[u32], signal: i32) -> Result<()> {
    for &pid in pids {
        if let Err(e) = host.exec.signal(pid, signal)
            && e.raw_os_error() != Some(libc::ESRCH)
        {
            return Err(e.into());
        }
    }
    let mut waited = Duration::ZERO;
    while pids
        .iter()
        .any(|pid| host.roots.proc_dir.join(pid.to_string()).exists())
    {
        if waited >= STOP_TIMEOUT {
            log::warn!("MiSTer: processes {pids:?} still running after {STOP_TIMEOUT:?}");
            break;
        }
        host.exec.sleep(STOP_POLL);
        waited += STOP_POLL;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Services
// ---------------------------------------------------------------------

/// The services MiSTer Linux ships.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Ssh,
    Ftp,
    Samba,
}

const INIT_D: &str = "/etc/init.d";
const SAMBA_SH: &str = "/media/fat/linux/samba.sh";
const SAMBA_SH_OFF: &str = "/media/fat/linux/_samba.sh";
const SMB_CONF: &str = "/etc/samba/smb.conf";
const FIREWALL_RULES: &str = "/media/fat/linux/iptables.up.rules";
const FIREWALL_HOOK: &str = "/etc/network/if-pre-up.d/iptables";
const IPTABLES_RESTORE: &str = "/usr/sbin/iptables-restore";

pub(crate) const SSHD: &str = "/usr/sbin/sshd";
pub(crate) const SSH_KEYGEN: &str = "/usr/bin/ssh-keygen";
const SSHD_LOCK: &str = "/var/lock/sshd";
pub(crate) const SSHD_PID: &str = "/var/run/sshd.pid";
const PROFTPD: &str = "/usr/sbin/proftpd";
const SMBD: &str = "/usr/sbin/smbd";
const NMBD: &str = "/usr/sbin/nmbd";
pub(crate) const SMBPASSWD: &str = "/usr/bin/smbpasswd";

/// The host keys `S50sshd`'s `ssh-keygen -A` creates when missing.
pub(crate) const HOST_KEY_TYPES: [&str; 3] = ["rsa", "ecdsa", "ed25519"];

impl Service {
    pub const ALL: [Service; 3] = [Service::Ssh, Service::Ftp, Service::Samba];

    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ssh => "SSH",
            Self::Ftp => "FTP",
            Self::Samba => "Samba",
        }
    }

    /// The init script when on at boot (`_` prefixed when off).
    pub fn init_script(self) -> &'static str {
        match self {
            Self::Ssh => "S50sshd",
            Self::Ftp => "S50proftpd",
            Self::Samba => "S91smb",
        }
    }

    /// Ports of its `iptables.up.rules` lines (`--dport <port> `).
    pub fn ports(self) -> &'static [u16] {
        match self {
            Self::Ssh => &[22],
            Self::Ftp => &[21],
            Self::Samba => &[137, 138, 139, 445],
        }
    }

    /// `comm` of its processes.
    pub fn daemons(self) -> &'static [&'static str] {
        match self {
            Self::Ssh => &["sshd"],
            Self::Ftp => &["proftpd"],
            Self::Samba => &["smbd", "nmbd"],
        }
    }

    /// Its main binary.
    fn binary(self) -> &'static str {
        match self {
            Self::Ssh => SSHD,
            Self::Ftp => PROFTPD,
            Self::Samba => SMBD,
        }
    }
}

/// Whether turning `service` on or off needs the user's confirmation:
/// disabling SSH (at boot or now) can leave no way in.
pub fn needs_confirmation(service: Service, on: bool) -> bool {
    service == Service::Ssh && !on
}

fn confirm(service: Service, on: bool, confirmed: bool) -> Result<()> {
    if needs_confirmation(service, on) && !confirmed {
        Err(ServiceError::ConfirmationRequired)
    } else {
        Ok(())
    }
}

/// The init script's name in `/etc/init.d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootScript {
    /// `S..`: run by `rcS`.
    Enabled,
    /// `_S..`: renamed off.
    Disabled,
    /// Neither: not installed.
    Missing,
}

/// State of a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceState {
    pub service: Service,
    /// The daemon's binary exists.
    pub installed: bool,
    pub boot_script: BootScript,
    /// Started at boot: the init script is enabled (and, for Samba,
    /// `samba.sh` exists).
    pub enabled_at_boot: bool,
    /// Its processes, oldest first.
    pub processes: Vec<Process>,
}

impl ServiceState {
    pub fn running(&self) -> bool {
        !self.processes.is_empty()
    }
}

fn init_path(host_roots: &Roots, name: &str) -> PathBuf {
    host_roots.map(INIT_D).join(name)
}

/// The init script's state.
pub fn boot_script(roots: &Roots, service: Service) -> BootScript {
    let on = init_path(roots, service.init_script());
    let off = init_path(roots, &format!("_{}", service.init_script()));
    if on.is_file() {
        BootScript::Enabled
    } else if off.is_file() {
        BootScript::Disabled
    } else {
        BootScript::Missing
    }
}

/// The state of `service` (a few `stat`s and one `/proc` scan).
pub fn state(roots: &Roots, service: Service) -> ServiceState {
    let mut all = states_with(roots, &[service]);
    all.pop().expect("one state per service")
}

/// The states of every service, with a single `/proc` scan.
pub fn states(roots: &Roots) -> Vec<ServiceState> {
    states_with(roots, &Service::ALL)
}

fn states_with(roots: &Roots, services: &[Service]) -> Vec<ServiceState> {
    let names: Vec<&str> = services.iter().flat_map(|s| s.daemons()).copied().collect();
    let procs = processes_named(roots, &names);
    services
        .iter()
        .map(|&service| {
            let boot_script = boot_script(roots, service);
            let enabled_at_boot = boot_script == BootScript::Enabled
                && (service != Service::Samba || roots.map(SAMBA_SH).is_file());
            ServiceState {
                service,
                installed: roots.map(service.binary()).is_file(),
                boot_script,
                enabled_at_boot,
                processes: procs
                    .iter()
                    .filter(|p| service.daemons().contains(&p.comm.as_str()))
                    .cloned()
                    .collect(),
            }
        })
        .collect()
}

/// Turns `service` on or off at boot and now, as `ssh_on.sh`/`ssh_off.sh`
/// and the FTP and Samba scripts do: on renames the init script (and
/// `_samba.sh`), opens the firewall ports and starts the daemons; off
/// stops them first, then renames and closes the ports.
pub fn set(host: &Host<'_>, service: Service, on: bool, confirmed: bool) -> Result<()> {
    confirm(service, on, confirmed)?;
    if on {
        set_enabled_at_boot(host, service, true, confirmed)?;
        start(host, service)
    } else {
        stop(host, service, confirmed)?;
        set_enabled_at_boot(host, service, false, confirmed)
    }
}

/// Turns `service` on or off at boot only (renames, firewall rules). The
/// SSH and FTP states are also saved for after Linux updates
/// ([`persist`]).
pub fn set_enabled_at_boot(
    host: &Host<'_>,
    service: Service,
    on: bool,
    confirmed: bool,
) -> Result<()> {
    confirm(service, on, confirmed)?;
    apply_boot_state(host, service, on)?;
    if service != Service::Samba
        && let Err(e) = persist::record_service(&host.roots, service, on)
    {
        log::warn!("MiSTer: cannot save the {} state: {e}", service.name());
    }
    Ok(())
}

/// [`set_enabled_at_boot`] without the confirmation and the saved copy
/// (the re-application after a Linux update).
pub(crate) fn apply_boot_state(host: &Host<'_>, service: Service, on: bool) -> Result<()> {
    let name = service.init_script();
    let current = boot_script(&host.roots, service);
    if current == BootScript::Missing {
        return Err(ServiceError::Missing(init_path(&host.roots, name)));
    }
    if service == Service::Samba {
        samba_sh_state(host, on)?;
    }
    let (from, to) = if on {
        (format!("_{name}"), name.to_owned())
    } else {
        (name.to_owned(), format!("_{name}"))
    };
    match current {
        BootScript::Enabled if on => {}
        BootScript::Disabled if !on => {}
        _ => {
            let (from, to) = (init_path(&host.roots, &from), init_path(&host.roots, &to));
            host.with_root(|| std::fs::rename(&from, &to))?;
            log::info!(
                "MiSTer: {} {} at boot",
                service.name(),
                if on { "enabled" } else { "disabled" }
            );
        }
    }
    update_firewall(host, service.ports(), on)
}

/// `samba.sh` (on) or `_samba.sh` (off). `samba_on.sh` moves `_samba.sh`
/// over an existing `samba.sh`, losing the password set in it; here an
/// existing `samba.sh` is kept, and a missing one is created with the
/// default password.
fn samba_sh_state(host: &Host<'_>, on: bool) -> Result<()> {
    let (on_path, off_path) = (host.path(SAMBA_SH), host.path(SAMBA_SH_OFF));
    if on {
        if on_path.is_file() {
            return Ok(());
        }
        if off_path.is_file() {
            std::fs::rename(&off_path, &on_path)?;
        } else {
            atomic::write_atomic(
                &on_path,
                security::samba_sh(security::SAMBA_USER, security::DEFAULT_SAMBA_PASSWORD)
                    .as_bytes(),
                Some(0o755),
            )?;
        }
    } else if on_path.is_file() {
        std::fs::rename(&on_path, &off_path)?;
    }
    Ok(())
}

/// The `iptables.up.rules` edit of the scripts for `ports`: on removes one
/// leading `#` of the matching lines (`sed 's/^#//'`), off makes their
/// leading `#`s a single one (`sed 's/^#*/#/'`). A line matches when it
/// contains `--dport <port> `.
pub fn edit_firewall_rules(text: &str, ports: &[u16], on: bool) -> String {
    let needles: Vec<String> = ports.iter().map(|p| format!("--dport {p} ")).collect();
    let mut out = String::with_capacity(text.len() + ports.len());
    for line in text.split_inclusive('\n') {
        if !needles.iter().any(|n| line.contains(n.as_str())) {
            out.push_str(line);
        } else if on {
            out.push_str(line.strip_prefix('#').unwrap_or(line));
        } else {
            out.push('#');
            out.push_str(line.trim_start_matches('#'));
        }
    }
    out
}

/// Edits the firewall rules when they exist, and loads them again when the
/// firewall hook is installed (the hook runs `iptables-restore` on them;
/// the binary is run directly).
fn update_firewall(host: &Host<'_>, ports: &[u16], on: bool) -> Result<()> {
    let rules_path = host.path(FIREWALL_RULES);
    let Ok(text) = std::fs::read_to_string(&rules_path) else {
        return Ok(());
    };
    let edited = edit_firewall_rules(&text, ports, on);
    if edited == text {
        return Ok(());
    }
    atomic::write_atomic(&rules_path, edited.as_bytes(), None)?;
    if host.path(FIREWALL_HOOK).is_file() {
        let program = host.path(IPTABLES_RESTORE);
        let out = host.exec.run(&Cmd {
            program: program.clone(),
            stdin: Some(edited.into_bytes()),
            ..Cmd::default()
        })?;
        check(&program, &out)?;
    }
    Ok(())
}

/// Starts `service` now, as its init script's `start` does. Daemons already
/// running are left alone. Samba starts even when it is off at boot
/// (`S91smb` itself exits without `samba.sh`); its password then comes
/// from `_samba.sh`.
pub fn start(host: &Host<'_>, service: Service) -> Result<()> {
    let st = state(&host.roots, service);
    match service {
        Service::Ssh => {
            if st.running() {
                return Ok(());
            }
            let keygen = host.path(SSH_KEYGEN);
            if !keygen.is_file() {
                // S50sshd: `[ -f /usr/bin/ssh-keygen ] || exit 0`
                return Err(ServiceError::Missing(keygen));
            }
            if missing_host_keys(&host.roots) {
                let out = host.with_root(|| run_umask(host, SSH_KEYGEN, &["-A"], 0o077))?;
                check(&keygen, &out)?;
            }
            let sshd = host.path(SSHD);
            let out = run_umask(host, SSHD, &[], 0o077)?;
            check(&sshd, &out)?;
            let _ = std::fs::write(host.path(SSHD_LOCK), b"");
        }
        Service::Ftp => {
            if st.running() {
                return Ok(());
            }
            let _ = std::fs::create_dir_all(host.path("/var/run/proftpd"));
            let wtmp = host.path("/var/log/wtmp");
            if !wtmp.exists() {
                let _ = std::fs::write(&wtmp, b"");
            }
            let out = host.run(PROFTPD, &[])?;
            check(&host.path(PROFTPD), &out)?;
        }
        Service::Samba => {
            let conf = host.path(SMB_CONF);
            if !conf.is_file() {
                return Err(ServiceError::Missing(conf));
            }
            for dir in [
                "/var/log/samba",
                "/tmp/samba",
                "/tmp/cache/samba",
                "/var/lib/samba/private",
            ] {
                let _ = std::fs::create_dir_all(host.path(dir));
            }
            for (daemon, binary) in [("smbd", SMBD), ("nmbd", NMBD)] {
                if st.processes.iter().any(|p| p.comm == daemon) {
                    continue;
                }
                let out = host.run(binary, &["-D"])?;
                check(&host.path(binary), &out)?;
            }
            // what S91smb's `samba.sh` does: `smbpasswd -a -s root`
            if let Some((user, password)) = security::samba_credentials(&host.roots) {
                security::run_smbpasswd(host, &user, &password)?;
            }
        }
    }
    log::info!("MiSTer: {} started", service.name());
    Ok(())
}

fn run_umask(host: &Host<'_>, program: &str, args: &[&str], umask: u32) -> io::Result<Output> {
    let mut cmd = Cmd::new(host.path(program), args);
    cmd.umask = Some(umask);
    host.exec.run(&cmd)
}

/// Whether one of the host keys `ssh-keygen -A` creates is missing.
pub(crate) fn missing_host_keys(roots: &Roots) -> bool {
    let dir = roots.map("/etc/ssh");
    HOST_KEY_TYPES
        .iter()
        .any(|t| !dir.join(format!("ssh_host_{t}_key")).is_file())
}

/// Stops `service` now: `SIGTERM` to its processes (`killall` of the init
/// scripts; `S91smb` sends `SIGKILL`, here Samba gets the chance to exit
/// cleanly too), then waits up to 3 s for them to exit. Stopping SSH needs
/// `confirmed`.
pub fn stop(host: &Host<'_>, service: Service, confirmed: bool) -> Result<()> {
    confirm(service, false, confirmed)?;
    let st = state(&host.roots, service);
    let pids: Vec<u32> = st.processes.iter().map(|p| p.pid).collect();
    terminate(host, &pids, libc::SIGTERM)?;
    if service == Service::Ssh {
        let _ = std::fs::remove_file(host.path(SSHD_LOCK));
    }
    if !pids.is_empty() {
        log::info!("MiSTer: {} stopped", service.name());
    }
    Ok(())
}

/// Sends `SIGHUP` to the listening `sshd` (its pid file, else the `sshd`
/// whose parent is init), which re-executes itself and loads its host keys
/// and configuration again. Nothing when SSH is not running.
pub(crate) fn reload_sshd(host: &Host<'_>) -> Result<()> {
    let from_file = std::fs::read_to_string(host.path(SSHD_PID))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|pid| host.roots.proc_dir.join(pid.to_string()).exists());
    let pid = from_file.or_else(|| {
        processes_named(&host.roots, &["sshd"])
            .into_iter()
            .find(|p| p.ppid == 1)
            .map(|p| p.pid)
    });
    if let Some(pid) = pid {
        host.exec.signal(pid, libc::SIGHUP)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// NTP
// ---------------------------------------------------------------------

pub(crate) const NTP_CONF: &str = "/etc/ntp.conf";
const NTPD: &str = "/usr/sbin/ntpd";
pub(crate) const NTPD_PID: &str = "/var/run/ntpd.pid";

/// The servers of an `ntp.conf` (`server` and `pool` lines), in order.
pub fn parse_ntp_servers(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut words = l.split_ascii_whitespace();
            match words.next() {
                Some("server" | "pool") => words.next().map(str::to_owned),
                _ => None,
            }
        })
        .collect()
}

/// `ntp.conf` with its `server` and `pool` lines replaced by one
/// `server <name> iburst` line per server, where the first one was (at
/// the top when there was none). Everything else is kept.
pub fn edit_ntp_servers(text: &str, servers: &[String]) -> String {
    let new_lines: String = servers
        .iter()
        .map(|s| format!("server {s} iburst\n"))
        .collect();
    let mut out = String::with_capacity(text.len() + new_lines.len());
    let mut inserted = false;
    for line in text.split_inclusive('\n') {
        let first = line.split_ascii_whitespace().next();
        if matches!(first, Some("server" | "pool")) {
            if !inserted {
                out.push_str(&new_lines);
                inserted = true;
            }
            continue;
        }
        out.push_str(line);
    }
    if !inserted {
        out.insert_str(0, &new_lines);
    }
    out
}

/// A host name or IPv4 address `ntpd` accepts here (the kernel has no
/// IPv6): letters, digits, `-` and `.`, 1 to 253 characters, no empty
/// label.
pub fn valid_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name
            .split('.')
            .all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

/// The NTP servers of `/etc/ntp.conf`.
pub fn ntp_servers(roots: &Roots) -> io::Result<Vec<String>> {
    Ok(parse_ntp_servers(&std::fs::read_to_string(
        roots.map(NTP_CONF),
    )?))
}

/// Replaces the NTP servers of `/etc/ntp.conf` (root remounted for the
/// write), restarts `ntpd` when it runs, and saves a copy for after Linux
/// updates ([`persist`]).
pub fn set_ntp_servers(host: &Host<'_>, servers: &[String]) -> Result<()> {
    if servers.is_empty() {
        return Err(ServiceError::Invalid("no NTP server".into()));
    }
    if let Some(bad) = servers.iter().find(|s| !valid_server_name(s)) {
        return Err(ServiceError::Invalid(format!("invalid NTP server: {bad}")));
    }
    let path = host.path(NTP_CONF);
    let text = std::fs::read_to_string(&path)?;
    let edited = edit_ntp_servers(&text, servers);
    if edited != text {
        host.with_root(|| atomic::write_atomic(&path, edited.as_bytes(), None))?;
        restart_ntpd(host, false)?;
    }
    if let Err(e) = persist::record_ntp(&host.roots, edited.as_bytes()) {
        log::warn!("MiSTer: cannot save the NTP configuration: {e}");
    }
    Ok(())
}

/// `S49ntp restart`: stops `ntpd` (its pid file, else any `ntpd`), then
/// runs `/usr/sbin/ntpd -g -p /var/run/ntpd.pid`. With `always` false,
/// nothing happens when `ntpd` is not running.
pub fn restart_ntpd(host: &Host<'_>, always: bool) -> Result<()> {
    let from_file = std::fs::read_to_string(host.path(NTPD_PID))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|pid| host.roots.proc_dir.join(pid.to_string()).exists());
    let pids: Vec<u32> = match from_file {
        Some(pid) => vec![pid],
        None => processes_named(&host.roots, &["ntpd"])
            .iter()
            .map(|p| p.pid)
            .collect(),
    };
    if pids.is_empty() && !always {
        return Ok(());
    }
    terminate(host, &pids, libc::SIGTERM)?;
    let _ = std::fs::remove_file(host.path(NTPD_PID));
    let out = host.run(NTPD, &["-g", "-p", NTPD_PID])?;
    check(&host.path(NTPD), &out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::mister::system::cifs::tests::FakeMount;
    use std::os::unix::fs::PermissionsExt;

    /// Fake processes: a `/proc` tree under the roots; `run` records the
    /// command and applies its effect (a daemon start adds its process),
    /// `signal` removes the process.
    pub(crate) struct FakeExec {
        pub proc_dir: PathBuf,
        pub runs: Mutex<Vec<Cmd>>,
        pub signals: Mutex<Vec<(u32, i32)>>,
        pub next_pid: Mutex<u32>,
        /// Exit status of runs whose program file name is the key.
        pub status: Mutex<Vec<(String, i32)>>,
        /// Standard output of runs whose program file name is the key.
        pub stdout: Mutex<Vec<(String, Vec<u8>)>>,
        /// Daemons that ignore `SIGTERM`.
        pub stubborn: Mutex<Vec<u32>>,
        pub slept: Mutex<Duration>,
    }

    impl FakeExec {
        pub fn new(roots: &Roots) -> Self {
            std::fs::create_dir_all(&roots.proc_dir).unwrap();
            Self {
                proc_dir: roots.proc_dir.clone(),
                runs: Mutex::new(Vec::new()),
                signals: Mutex::new(Vec::new()),
                next_pid: Mutex::new(100),
                status: Mutex::new(Vec::new()),
                stdout: Mutex::new(Vec::new()),
                stubborn: Mutex::new(Vec::new()),
                slept: Mutex::new(Duration::ZERO),
            }
        }

        pub fn add_process(&self, comm: &str, ppid: u32) -> u32 {
            let mut next = self.next_pid.lock().unwrap();
            let pid = *next;
            *next += 1;
            let dir = self.proc_dir.join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("stat"),
                format!("{pid} ({comm}) S {ppid} {pid} {pid} 0 -1 4194560 0 0"),
            )
            .unwrap();
            // the kernel shows the same name in `comm`
            std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
            pid
        }

        pub fn programs(&self) -> Vec<String> {
            self.runs
                .lock()
                .unwrap()
                .iter()
                .map(|c| {
                    let name = c
                        .program
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned();
                    if c.args.is_empty() {
                        name
                    } else {
                        format!("{name} {}", c.args.join(" "))
                    }
                })
                .collect()
        }
    }

    impl Exec for FakeExec {
        fn run(&self, cmd: &Cmd) -> io::Result<Output> {
            self.runs.lock().unwrap().push(cmd.clone());
            let name = cmd
                .program
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let status = self
                .status
                .lock()
                .unwrap()
                .iter()
                .find(|(n, _)| *n == name)
                .map_or(0, |(_, s)| *s);
            if status == 0 {
                match name.as_str() {
                    "sshd" | "proftpd" | "smbd" | "nmbd" | "ntpd" => {
                        self.add_process(&name, 1);
                    }
                    _ => {}
                }
            }
            let stdout = self
                .stdout
                .lock()
                .unwrap()
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, o)| o.clone())
                .unwrap_or_default();
            Ok(Output {
                status: Some(status),
                stdout,
            })
        }

        fn signal(&self, pid: u32, signal: i32) -> io::Result<()> {
            self.signals.lock().unwrap().push((pid, signal));
            let dir = self.proc_dir.join(pid.to_string());
            if !dir.exists() {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            if signal != libc::SIGHUP && !self.stubborn.lock().unwrap().contains(&pid) {
                std::fs::remove_dir_all(dir).unwrap();
            }
            Ok(())
        }

        fn sleep(&self, d: Duration) {
            *self.slept.lock().unwrap() += d;
        }
    }

    /// A fake root mount: counts the remounts.
    pub(crate) struct FakeRootOps {
        pub flags: Mutex<u64>,
        pub remounts: Arc<Mutex<u32>>,
    }

    impl MountOps for FakeRootOps {
        fn mount_flags(&self, _: &Path) -> io::Result<u64> {
            Ok(*self.flags.lock().unwrap())
        }
        fn remount(&self, _: &Path, flags: u64) -> io::Result<()> {
            *self.remounts.lock().unwrap() += 1;
            *self.flags.lock().unwrap() = if flags & 1 != 0 { 0x0001 } else { 0 };
            Ok(())
        }
        fn sync(&self) {}
    }

    /// A fake MiSTer: the release 260912 files the services use, under a
    /// temporary directory.
    pub(crate) struct Fixture {
        pub dir: tempfile::TempDir,
        pub roots: Roots,
        pub exec: FakeExec,
        pub root: RootRwManager<FakeRootOps>,
        pub mounts: FakeMount,
        remounts: Arc<Mutex<u32>>,
    }

    pub(crate) const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mister-system/release-260912"
    );

    impl Fixture {
        pub fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let roots = Roots::under(dir.path());
            let etc = roots.map("/etc");
            for d in [
                "/etc/init.d",
                "/etc/ssh",
                "/etc/samba",
                "/etc/network/if-pre-up.d",
                "/usr/sbin",
                "/usr/bin",
                "/var/run",
                "/var/lock",
                "/var/log",
                "/run",
                "/tmp",
                "/media/fat/linux",
                "/media/fat/Scripts",
            ] {
                std::fs::create_dir_all(roots.map(d)).unwrap();
            }
            for f in ["S49ntp", "S50proftpd", "S50sshd", "S91smb", "S99user"] {
                std::fs::write(etc.join("init.d").join(f), "#!/bin/sh\n").unwrap();
            }
            for f in ["shadow", "ntp.conf", "proftpd.conf"] {
                std::fs::copy(Path::new(FIXTURES).join("etc").join(f), etc.join(f)).unwrap();
            }
            std::fs::set_permissions(etc.join("shadow"), std::fs::Permissions::from_mode(0o600))
                .unwrap();
            for t in ["rsa", "ecdsa", "ed25519", "dsa"] {
                let name = format!("ssh_host_{t}_key.pub");
                std::fs::copy(
                    Path::new(FIXTURES).join("etc/ssh").join(&name),
                    etc.join("ssh").join(&name),
                )
                .unwrap();
                std::fs::write(etc.join("ssh").join(format!("ssh_host_{t}_key")), "key").unwrap();
            }
            std::fs::write(etc.join("samba/smb.conf"), "[global]\n").unwrap();
            std::fs::copy(
                Path::new(FIXTURES).join("linux/_samba.sh"),
                roots.map(SAMBA_SH_OFF),
            )
            .unwrap();
            for b in [
                SSHD,
                SSH_KEYGEN,
                PROFTPD,
                SMBD,
                NMBD,
                SMBPASSWD,
                NTPD,
                IPTABLES_RESTORE,
                "/usr/sbin/iptables",
                "/usr/bin/nmblookup",
            ] {
                std::fs::write(roots.map(b), "ELF").unwrap();
            }
            std::fs::write(roots.map("/MiSTer.version"), "260912").unwrap();
            let exec = FakeExec::new(&roots);
            let mounts = FakeMount::new();
            mounts.set_table(roots.proc_dir.join("self/mounts"));
            let remounts = Arc::new(Mutex::new(0));
            Self {
                dir,
                roots,
                exec,
                root: RootRwManager::new(
                    "/",
                    FakeRootOps {
                        flags: Mutex::new(0x0001),
                        remounts: Arc::clone(&remounts),
                    },
                ),
                mounts,
                remounts,
            }
        }

        pub fn host(&self) -> Host<'_> {
            Host {
                roots: self.roots.clone(),
                root: &self.root,
                exec: &self.exec,
                mounts: &self.mounts,
            }
        }

        pub fn remounts(&self) -> u32 {
            *self.remounts.lock().unwrap()
        }

        pub fn read(&self, abs: &str) -> String {
            std::fs::read_to_string(self.roots.map(abs)).unwrap()
        }
    }

    #[test]
    fn parses_proc_stat() {
        assert_eq!(
            parse_stat("612 (sshd) S 1 612 612 0 -1"),
            Some(Process {
                pid: 612,
                ppid: 1,
                comm: "sshd".into()
            })
        );
        // comm with spaces and parentheses ends at the last `)`
        assert_eq!(
            parse_stat("7 (a) b (c)) R 3 7").map(|p| (p.comm, p.ppid)),
            Some(("a) b (c)".into(), 3))
        );
        assert_eq!(parse_stat("x (sshd) S 1"), None);
        assert_eq!(parse_stat("1 (init"), None);
        assert_eq!(parse_stat("1 (init) S"), None);
    }

    /// The scan before wave 6: every `/proc/<pid>/stat` read and parsed.
    fn processes_named_by_stat(roots: &Roots, names: &[&str]) -> Vec<Process> {
        let mut found: Vec<Process> = std::fs::read_dir(&roots.proc_dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .unwrap()
                    .bytes()
                    .all(|b| b.is_ascii_digit())
            })
            .filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
            .filter_map(|stat| parse_stat(&stat))
            .filter(|p| names.contains(&p.comm.as_str()))
            .collect();
        found.sort_by_key(|p| p.pid);
        found
    }

    #[test]
    fn the_comm_scan_finds_what_the_stat_scan_found() {
        let t = tempfile::tempdir().unwrap();
        let roots = Roots::under(t.path());
        // what the kernel shows: the same name in `stat` and `comm`
        let add = |pid: u32, comm: &str, ppid: u32| {
            let dir = roots.proc_dir.join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("stat"), format!("{pid} ({comm}) S {ppid} 0 0")).unwrap();
            std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
        };
        add(1, "init", 0);
        add(2, "kthreadd", 0);
        add(40, "kworker/u4:1-events_unbound", 2);
        add(612, "sshd", 1);
        add(700, "sshd", 612);
        add(650, "smbd", 1);
        add(651, "nmbd", 1);
        add(90, "a (sshd) b", 1);
        add(91, "sshd-session", 612);
        add(412, "ntpd", 1);
        // not processes, or gone meanwhile
        std::fs::create_dir_all(roots.proc_dir.join("self")).unwrap();
        std::fs::create_dir_all(roots.proc_dir.join("sys/kernel")).unwrap();
        std::fs::create_dir_all(roots.proc_dir.join("999")).unwrap();
        for names in [
            &["sshd"][..],
            &["smbd", "nmbd"],
            &["proftpd"],
            &["ntpd"],
            &["a (sshd) b"],
            &["sshd", "proftpd", "smbd", "nmbd"],
            &[],
        ] {
            let found = processes_named(&roots, names);
            assert_eq!(found, processes_named_by_stat(&roots, names), "{names:?}");
            assert_eq!(any_process_named(&roots, names), !found.is_empty());
        }
        assert_eq!(
            processes_named(&roots, &["sshd"])
                .iter()
                .map(|p| (p.pid, p.ppid))
                .collect::<Vec<_>>(),
            [(612, 1), (700, 612)]
        );
        // no /proc
        let none = Roots::under(&t.path().join("none"));
        assert!(processes_named(&none, &["sshd"]).is_empty());
        assert!(!any_process_named(&none, &["sshd"]));
    }

    #[test]
    fn comm_is_read_without_its_newline() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("comm");
        let mut buf = [0u8; 80];
        std::fs::write(&path, "sshd\n").unwrap();
        assert_eq!(read_comm(&path, &mut buf), Some("sshd"));
        std::fs::write(&path, "").unwrap();
        assert_eq!(read_comm(&path, &mut buf), None);
        // longer than any comm: not a process name
        std::fs::write(&path, "x".repeat(80)).unwrap();
        assert_eq!(read_comm(&path, &mut buf), None);
        assert_eq!(read_comm(&t.path().join("gone"), &mut buf), None);
    }

    #[test]
    fn release_260912_state() {
        let f = Fixture::new();
        f.exec.add_process("sshd", 1);
        f.exec.add_process("proftpd", 1);
        f.exec.add_process("bash", 1);
        let all = states(&f.roots);
        assert_eq!(all.len(), 3);
        let ssh = &all[0];
        assert!(ssh.installed && ssh.enabled_at_boot && ssh.running());
        assert_eq!(ssh.boot_script, BootScript::Enabled);
        assert!(all[1].enabled_at_boot && all[1].running());
        // Samba: S91smb present but no samba.sh, so off
        let smb = &all[2];
        assert_eq!(smb.boot_script, BootScript::Enabled);
        assert!(!smb.enabled_at_boot && !smb.running());
    }

    #[test]
    fn disabling_ssh_needs_a_confirmation() {
        let f = Fixture::new();
        let h = f.host();
        assert!(needs_confirmation(Service::Ssh, false));
        assert!(!needs_confirmation(Service::Ssh, true));
        assert!(!needs_confirmation(Service::Ftp, false));
        for r in [
            set(&h, Service::Ssh, false, false),
            set_enabled_at_boot(&h, Service::Ssh, false, false),
            stop(&h, Service::Ssh, false),
        ] {
            assert!(matches!(r, Err(ServiceError::ConfirmationRequired)));
        }
        assert_eq!(boot_script(&f.roots, Service::Ssh), BootScript::Enabled);
        assert_eq!(f.remounts(), 0);
    }

    #[test]
    fn ssh_off_and_on_like_the_scripts() {
        let f = Fixture::new();
        let h = f.host();
        let sshd = f.exec.add_process("sshd", 1);
        let session = f.exec.add_process("sshd", sshd);
        std::fs::write(
            f.roots.map(FIREWALL_RULES),
            "*filter\n-A INPUT -p tcp -m state --state NEW --dport 22 -j ACCEPT\n\
             -A INPUT -p tcp -m state --state NEW --dport 2222 -j ACCEPT\nCOMMIT\n",
        )
        .unwrap();
        set(&h, Service::Ssh, false, true).unwrap();
        // killall sshd: the listener and the sessions
        assert_eq!(
            *f.exec.signals.lock().unwrap(),
            [(sshd, libc::SIGTERM), (session, libc::SIGTERM)]
        );
        assert_eq!(boot_script(&f.roots, Service::Ssh), BootScript::Disabled);
        assert!(f.roots.map("/etc/init.d/_S50sshd").is_file());
        // remounted read-write, then read-only again
        assert_eq!(f.remounts(), 2);
        assert_eq!(
            f.read(FIREWALL_RULES),
            "*filter\n#-A INPUT -p tcp -m state --state NEW --dport 22 -j ACCEPT\n\
             -A INPUT -p tcp -m state --state NEW --dport 2222 -j ACCEPT\nCOMMIT\n"
        );
        // no firewall hook: the rules are not loaded
        assert!(f.exec.programs().is_empty());
        // saved for after a Linux update
        assert_eq!(
            persist::load(&f.roots).unwrap().ssh,
            Some(false),
            "SSH state recorded"
        );

        std::fs::write(f.roots.map(FIREWALL_HOOK), "#!/bin/bash\n").unwrap();
        set(&h, Service::Ssh, true, false).unwrap();
        assert_eq!(boot_script(&f.roots, Service::Ssh), BootScript::Enabled);
        assert_eq!(f.exec.programs(), ["iptables-restore", "sshd"]);
        let runs = f.exec.runs.lock().unwrap();
        assert_eq!(
            runs[0].stdin.as_deref(),
            Some(
                &b"*filter\n-A INPUT -p tcp -m state --state NEW --dport 22 -j ACCEPT\n\
                   -A INPUT -p tcp -m state --state NEW --dport 2222 -j ACCEPT\nCOMMIT\n"[..]
            )
        );
        assert_eq!(runs[1].umask, Some(0o077));
        assert_eq!(runs[1].program, f.roots.map(SSHD));
        drop(runs);
        assert!(f.roots.map(SSHD_LOCK).exists());
        assert!(state(&f.roots, Service::Ssh).running());
        assert_eq!(persist::load(&f.roots).unwrap().ssh, Some(true));
    }

    #[test]
    fn ssh_start_generates_missing_host_keys_first() {
        let f = Fixture::new();
        let h = f.host();
        std::fs::remove_file(f.roots.map("/etc/ssh/ssh_host_ed25519_key")).unwrap();
        start(&h, Service::Ssh).unwrap();
        assert_eq!(f.exec.programs(), ["ssh-keygen -A", "sshd"]);
        assert_eq!(f.remounts(), 2);
        // already running: nothing more
        start(&h, Service::Ssh).unwrap();
        assert_eq!(f.exec.runs.lock().unwrap().len(), 2);
        // no ssh-keygen: S50sshd exits
        let g = Fixture::new();
        std::fs::remove_file(g.roots.map(SSH_KEYGEN)).unwrap();
        assert!(matches!(
            start(&g.host(), Service::Ssh),
            Err(ServiceError::Missing(_))
        ));
    }

    #[test]
    fn ftp_start_failure_is_reported() {
        let f = Fixture::new();
        f.exec.status.lock().unwrap().push(("proftpd".into(), 1));
        let err = start(&f.host(), Service::Ftp).unwrap_err();
        assert!(matches!(
            err,
            ServiceError::Failed {
                status: Some(1),
                ..
            }
        ));
        assert!(f.roots.map("/var/run/proftpd").is_dir());
        assert!(f.roots.map("/var/log/wtmp").is_file());
    }

    #[test]
    fn ftp_off_at_boot_only() {
        let f = Fixture::new();
        let pid = f.exec.add_process("proftpd", 1);
        set_enabled_at_boot(&f.host(), Service::Ftp, false, false).unwrap();
        assert_eq!(boot_script(&f.roots, Service::Ftp), BootScript::Disabled);
        // still running
        assert!(f.roots.proc_dir.join(pid.to_string()).exists());
        assert_eq!(persist::load(&f.roots).unwrap().ftp, Some(false));
        // already off: no remount
        let n = f.remounts();
        set_enabled_at_boot(&f.host(), Service::Ftp, false, false).unwrap();
        assert_eq!(f.remounts(), n);
    }

    #[test]
    fn samba_on_keeps_an_existing_samba_sh() {
        let f = Fixture::new();
        let h = f.host();
        std::fs::write(
            f.roots.map(FIREWALL_RULES),
            "#-A INPUT -p udp --dport 137 -j ACCEPT\n##-A INPUT -p tcp --dport 445 -j ACCEPT\n",
        )
        .unwrap();
        set(&h, Service::Samba, true, false).unwrap();
        assert!(f.roots.map(SAMBA_SH).is_file());
        assert!(!f.roots.map(SAMBA_SH_OFF).exists());
        assert!(state(&f.roots, Service::Samba).enabled_at_boot);
        assert_eq!(
            f.read(FIREWALL_RULES),
            "-A INPUT -p udp --dport 137 -j ACCEPT\n#-A INPUT -p tcp --dport 445 -j ACCEPT\n"
        );
        assert_eq!(
            f.exec.programs(),
            ["smbd -D", "nmbd -D", "smbpasswd -a -s root"]
        );
        assert_eq!(
            f.exec.runs.lock().unwrap()[2].stdin.as_deref(),
            Some(&b"1\n1\n"[..])
        );
        // not recorded for Linux updates: samba.sh is on the SD card
        assert_eq!(persist::load(&f.roots), None);

        set(&h, Service::Samba, false, false).unwrap();
        assert!(!f.roots.map(SAMBA_SH).exists());
        assert!(f.roots.map(SAMBA_SH_OFF).is_file());
        assert_eq!(boot_script(&f.roots, Service::Samba), BootScript::Disabled);
        assert!(!state(&f.roots, Service::Samba).running());
        assert_eq!(
            f.read(FIREWALL_RULES),
            "#-A INPUT -p udp --dport 137 -j ACCEPT\n#-A INPUT -p tcp --dport 445 -j ACCEPT\n"
        );

        // samba.sh with a password and a stray _samba.sh: samba.sh is kept
        std::fs::write(f.roots.map(SAMBA_SH), security::samba_sh("root", "secret")).unwrap();
        set_enabled_at_boot(&h, Service::Samba, true, false).unwrap();
        assert!(f.read(SAMBA_SH).contains("SAMBA_PASS='secret'"));
        assert!(f.roots.map(SAMBA_SH_OFF).is_file());
    }

    #[test]
    fn samba_without_any_samba_sh_gets_one() {
        let f = Fixture::new();
        std::fs::remove_file(f.roots.map(SAMBA_SH_OFF)).unwrap();
        set_enabled_at_boot(&f.host(), Service::Samba, true, false).unwrap();
        assert_eq!(
            security::samba_credentials(&f.roots),
            Some(("root".into(), "1".into()))
        );
    }

    #[test]
    fn missing_init_script_is_an_error() {
        let f = Fixture::new();
        std::fs::remove_file(f.roots.map("/etc/init.d/S50proftpd")).unwrap();
        assert!(matches!(
            set_enabled_at_boot(&f.host(), Service::Ftp, false, false),
            Err(ServiceError::Missing(_))
        ));
        assert_eq!(f.remounts(), 0);
    }

    #[test]
    fn stop_waits_for_the_processes_but_not_forever() {
        let f = Fixture::new();
        let a = f.exec.add_process("smbd", 1);
        let b = f.exec.add_process("nmbd", 1);
        f.exec.stubborn.lock().unwrap().push(b);
        stop(&f.host(), Service::Samba, false).unwrap();
        assert_eq!(
            *f.exec.signals.lock().unwrap(),
            [(a, libc::SIGTERM), (b, libc::SIGTERM)]
        );
        assert_eq!(*f.exec.slept.lock().unwrap(), STOP_TIMEOUT);
    }

    #[test]
    fn firewall_rule_edits_match_sed() {
        let text = "a --dport 22 b\n##a --dport 22 b\n#a --dport 21 b\nx --dport 22\n";
        assert_eq!(
            edit_firewall_rules(text, &[22], false),
            "#a --dport 22 b\n#a --dport 22 b\n#a --dport 21 b\nx --dport 22\n"
        );
        assert_eq!(
            edit_firewall_rules(text, &[22], true),
            "a --dport 22 b\n#a --dport 22 b\n#a --dport 21 b\nx --dport 22\n"
        );
        // no final newline
        assert_eq!(
            edit_firewall_rules("#--dport 21 ", &[21], true),
            "--dport 21 "
        );
    }

    #[test]
    fn ntp_servers_are_replaced_in_place() {
        let text = std::fs::read_to_string(Path::new(FIXTURES).join("etc/ntp.conf")).unwrap();
        assert_eq!(
            parse_ntp_servers(&text),
            [
                "0.pool.ntp.org",
                "1.pool.ntp.org",
                "2.pool.ntp.org",
                "3.pool.ntp.org"
            ]
        );
        let edited = edit_ntp_servers(&text, &["192.168.1.1".into(), "time.lan".into()]);
        assert!(edited.starts_with("server 192.168.1.1 iburst\nserver time.lan iburst\n\n"));
        assert!(edited.ends_with("restrict [::1]\n"));
        assert_eq!(parse_ntp_servers(&edited), ["192.168.1.1", "time.lan"]);
        assert_eq!(
            edit_ntp_servers("driftfile x\n", &["a".into()]),
            "server a iburst\ndriftfile x\n"
        );
        assert!(valid_server_name("0.pool.ntp.org"));
        assert!(valid_server_name("10.0.0.1"));
        for bad in ["", "a b", "a..b", "-a", "a;reboot", "a\nserver b", "::1"] {
            assert!(!valid_server_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn set_ntp_servers_restarts_a_running_ntpd() {
        let f = Fixture::new();
        let h = f.host();
        let pid = f.exec.add_process("ntpd", 1);
        std::fs::write(f.roots.map(NTPD_PID), format!("{pid}\n")).unwrap();
        set_ntp_servers(&h, &["time.lan".into()]).unwrap();
        assert_eq!(parse_ntp_servers(&f.read(NTP_CONF)), ["time.lan"]);
        assert_eq!(*f.exec.signals.lock().unwrap(), [(pid, libc::SIGTERM)]);
        assert_eq!(f.exec.programs(), ["ntpd -g -p /var/run/ntpd.pid"]);
        assert_eq!(f.remounts(), 2);
        // the copy for Linux updates
        assert_eq!(f.read("/media/fat/linux/ntp.conf"), f.read(NTP_CONF));
        assert!(matches!(
            set_ntp_servers(&h, &["bad name".into()]),
            Err(ServiceError::Invalid(_))
        ));
        assert!(matches!(
            set_ntp_servers(&h, &[]),
            Err(ServiceError::Invalid(_))
        ));
    }

    #[test]
    fn job_runs_in_the_background_and_wakes() {
        let woken = Arc::new(AtomicBool::new(false));
        let w = Arc::clone(&woken);
        let job = Job::spawn(
            "test",
            Some(Arc::new(move || w.store(true, Ordering::SeqCst))),
            || 42,
        )
        .unwrap();
        // the waker runs right after the result is published
        while !woken.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        assert!(job.is_done());
        assert_eq!(job.take(), Some(42));
        assert_eq!(job.take(), None);
    }

    #[test]
    fn system_exec_runs_a_binary_without_a_shell() {
        let exec = SystemExec;
        let mut cmd = Cmd::new("/bin/cat", &[]);
        cmd.stdin = Some(b"a;b $(x)\n".to_vec());
        cmd.capture = true;
        let out = exec.run(&cmd).unwrap();
        assert!(out.success());
        assert_eq!(out.stdout, b"a;b $(x)\n");
        let out = exec.run(&Cmd::new("/bin/sh", &["-c", "exit 3"])).unwrap();
        assert_eq!(out.status, Some(3));
        assert!(exec.run(&Cmd::new("/nonexistent/x", &[])).is_err());
        // the environment is init's
        let mut env = Cmd::new("/usr/bin/env", &[]);
        env.capture = true;
        let out = exec.run(&env).unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("PATH={INIT_PATH}\n")
        );
    }
}
