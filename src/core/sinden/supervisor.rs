//! The supervisor thread: runs the driver (or follows the system's), keeps
//! the guns' status, re-logs the driver's records, and stops it.
//!
//! One thread, started by [`super::sync`] at the first Sinden and ended
//! at the last one, blocked in `poll(2)` on what can happen:
//!
//! * its stop event (an `eventfd` the UI thread signals);
//! * the child's standard error (its log; end of file: it exited);
//! * until the driver listens: an `inotify` watch of the socket's private
//!   folder (the socket appearing), with a deadline;
//! * then the subscription connection (the guns' status events).
//!
//! No timer while things run: a timeout is only the deadline of a step
//! (the socket appearing, a stop) or the wait before a restart.
//!
//! The thread tells the UI thread (posted functions, [`Notifier`]) only
//! what changes which guns are usable: the driver given up, its program
//! missing, a gun's driver stopped or started again. The gun manager then
//! scans again and drops (or lists) the guns the driver does not serve.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::protocol::{self, GunStatus, Lines, Message};
use crate::core::sys::{self, EventFd};
use crate::core::window::UiThread;

/// What the supervisor is doing, for the menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// No Sinden: nothing runs.
    #[default]
    Idle,
    /// Starting the driver, or waiting before a restart.
    Starting,
    /// The program is missing and being downloaded (MiSTer): the Sinden is
    /// disabled meanwhile.
    Installing,
    /// A driver answers: MiSTerStation's child, or the system's service.
    Running { system: bool },
    /// The driver's program is not there (or cannot be run), and could not
    /// be downloaded: the Sinden is disabled until a new Sinden is plugged
    /// or the program installed.
    NotInstalled,
    /// The driver kept stopping: the Sinden is disabled, the driver not
    /// restarted until a new Sinden.
    Failed,
}

/// What the supervisor thread shares with the UI thread.
#[derive(Debug, Default)]
pub struct Shared {
    pub phase: Phase,
    /// The control API of the driver in use.
    pub socket: Option<PathBuf>,
    /// The guns the driver reports, by player.
    pub guns: Vec<GunStatus>,
}

pub type SharedRef = Arc<Mutex<Shared>>;

pub fn lock(shared: &SharedRef) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Delays and bounds (tests shorten them).
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// The wait before the first restart, doubled at each failure in a
    /// row.
    pub restart: Duration,
    /// Failures in a row before giving up.
    pub max_failures: u32,
    /// A driver that ran this long resets the count.
    pub healthy_after: Duration,
    /// How long the driver has to open its socket.
    pub socket_wait: Duration,
    /// How long a stopping driver has before `SIGKILL`.
    pub stop_wait: Duration,
    /// How long a request (and the probe of the system's driver) waits.
    pub request: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            restart: Duration::from_secs(1),
            max_failures: 5,
            healthy_after: Duration::from_secs(60),
            socket_wait: Duration::from_secs(10),
            stop_wait: Duration::from_secs(3),
            request: Duration::from_millis(500),
        }
    }
}

/// Builds the command running the driver's program with `args` (tests run
/// a fake driver).
pub type CommandBuilder = fn(&Path, &[OsString]) -> Command;

/// Everything the thread needs, gathered on the UI thread.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The driver's program (`None`: not found).
    pub program: Option<PathBuf>,
    /// `--config`: the file under the ES folder.
    pub config: PathBuf,
    /// The private folders the socket may go to, best first (each made
    /// mode 0700); the socket is `sinden-driver.sock` in the first usable.
    pub socket_dirs: Vec<PathBuf>,
    /// The system service's control socket.
    pub system_socket: PathBuf,
    /// `--set KEY=VALUE` arguments: keys forced over the file.
    pub set: Vec<(String, String)>,
    pub timing: Timing,
    pub command: CommandBuilder,
}

/// The socket's name in its private folder.
pub const SOCKET_NAME: &str = "sinden-driver.sock";

/// The plain command: the program and its arguments.
pub fn plain_command(program: &Path, args: &[OsString]) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    command
}

/// The driver's command line (after the program).
#[must_use]
pub fn arguments(config: &Path, socket: &Path, set: &[(String, String)]) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "service".into(),
        "run".into(),
        "--config".into(),
        config.into(),
        "--socket".into(),
        socket.into(),
    ];
    for (key, value) in set {
        args.push("--set".into());
        args.push(format!("{key}={value}").into());
    }
    args.push("--exit-on-stdin-eof".into());
    args
}

/// How a run of the driver ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    /// Asked to stop.
    Stopped,
    /// It stopped or failed: restart.
    Failed,
    /// Its program is missing or cannot be run: why.
    Missing(String),
}

/// Why the driver's program is missing: `program` is where it was looked
/// for (`None`: nowhere, not in `PATH`).
#[must_use]
pub fn not_found(program: Option<&Path>) -> String {
    match program {
        Some(path) => format!("program not found at {}", path.display()),
        None => format!("no {} program found in PATH", super::PROGRAM_NAME),
    }
}

/// How the supervisor thread tells the UI thread what changed (a posted
/// function runs at its next update: no polling on either side).
pub struct Notifier {
    ui: UiThread,
    /// The start the thread belongs to ([`super::start_supervisor`]).
    generation: u64,
}

impl Notifier {
    #[must_use]
    pub fn new(ui: UiThread, generation: u64) -> Self {
        Self { ui, generation }
    }

    /// The guns the driver serves changed: the gun manager scans again.
    fn rescan(&self) {
        self.ui.post(crate::core::gun_manager::rescan);
    }

    /// The program is missing or cannot be run.
    fn missing(&self, program: Option<PathBuf>, why: String) {
        let generation = self.generation;
        self.ui
            .post(move || super::on_missing(generation, program.as_deref(), &why));
    }
}

/// The thread: probes the system's driver, else runs the program, and
/// restarts with a growing delay until stopped or given up.
pub fn run(plan: &Plan, shared: &SharedRef, stop: &EventFd, notify: &Notifier) {
    let mut failures = 0u32;
    loop {
        lock(shared).phase = Phase::Starting;
        let started = Instant::now();
        let end = if protocol::answers_version(&plan.system_socket, plan.timing.request) {
            log::info!(
                "Sinden driver: the system's service answers at {}, using it",
                plan.system_socket.display()
            );
            follow_system(plan, shared, stop, notify)
        } else {
            run_child(plan, shared, stop, notify)
        };
        {
            let mut s = lock(shared);
            s.guns.clear();
            s.socket = None;
        }
        match end {
            End::Stopped => {
                lock(shared).phase = Phase::Idle;
                return;
            }
            End::Missing(why) => {
                lock(shared).phase = Phase::NotInstalled;
                notify.missing(plan.program.clone(), why);
                return;
            }
            End::Failed => {}
        }
        if started.elapsed() >= plan.timing.healthy_after {
            failures = 0;
        }
        failures += 1;
        if failures > plan.timing.max_failures {
            log::warn!(
                "Sinden driver: gave up after {failures} failures in a row, the Sinden is disabled until it is plugged again"
            );
            lock(shared).phase = Phase::Failed;
            notify.rescan();
            return;
        }
        let delay = plan.timing.restart * 2u32.saturating_pow(failures - 1);
        log::warn!("Sinden driver: restarting in {} ms", delay.as_millis());
        lock(shared).phase = Phase::Starting;
        if wait_stop(stop, Some(delay)) {
            lock(shared).phase = Phase::Idle;
            return;
        }
    }
}

/// Waits for the stop event at most `timeout` (`None`: forever); whether
/// it came.
fn wait_stop(stop: &EventFd, timeout: Option<Duration>) -> bool {
    let deadline = timeout.map(|t| Instant::now() + t);
    loop {
        let ms = deadline.map_or(-1, remaining_ms);
        match sys::poll_in(stop, ms) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            // a failed wait stops too: never a busy loop
            result => return result.unwrap_or(true),
        }
    }
}

/// Milliseconds until `deadline` (0 when past), for `poll`.
fn remaining_ms(deadline: Instant) -> i32 {
    let left = deadline.saturating_duration_since(Instant::now());
    // rounded up: a wait never ends before its deadline
    i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
}

/// Follows the system's service until stopped or until it goes away.
fn follow_system(plan: &Plan, shared: &SharedRef, stop: &EventFd, notify: &Notifier) -> End {
    let socket = &plan.system_socket;
    let Ok(mut sub) = subscribe(socket, plan.timing.request) else {
        return End::Failed;
    };
    {
        let mut s = lock(shared);
        s.phase = Phase::Running { system: true };
        s.socket = Some(socket.clone());
    }
    let mut lines = Lines::default();
    loop {
        let mut fds = [sys::poll_entry(stop), sys::poll_entry(&sub)];
        match sys::poll(&mut fds, -1) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return End::Failed,
        }
        if fds[0].revents != 0 {
            return End::Stopped;
        }
        if fds[1].revents != 0 && !read_messages(&mut sub, &mut lines, shared, notify) {
            log::warn!("Sinden driver: the system's service closed the connection");
            return End::Failed;
        }
    }
}

/// Opens a subscription: connects, sends `subscribe`. The answer and the
/// events are read by the caller's loop.
fn subscribe(socket: &Path, timeout: Duration) -> io::Result<UnixStream> {
    let mut stream = protocol::connect(socket, timeout)?;
    stream.write_all(protocol::request(1, "subscribe", None).as_bytes())?;
    // read when poll says so: no timeout needed on reads
    stream.set_read_timeout(None)?;
    Ok(stream)
}

/// Reads what the subscription has and applies it; `false` at its end.
fn read_messages(
    sub: &mut UnixStream,
    lines: &mut Lines,
    shared: &SharedRef,
    notify: &Notifier,
) -> bool {
    let mut buf = [0u8; 4096];
    let n = match sub.read(&mut buf) {
        Ok(0) => return false,
        Ok(n) => n,
        Err(e) if e.kind() == io::ErrorKind::Interrupted => return true,
        Err(_) => return false,
    };
    lines.push(&buf[..n], |line| {
        apply(protocol::message(line), shared, notify);
    });
    true
}

/// A gun's USB device as the gun manager names it (canonical, as
/// `sysfs::usb_device` gives it).
fn canonical(mut gun: GunStatus) -> GunStatus {
    if let Some(device) = &gun.device
        && let Ok(real) = std::fs::canonicalize(device)
    {
        gun.device = Some(real);
    }
    gun
}

/// Logs a gun's mode when it changes (the joystick mode is the only one
/// MiSTerStation supports: a system's service may have another), and one
/// warning when its driver stops while the gun is still plugged (the camera
/// cannot be opened, the serial port failed...: the Sinden is then disabled,
/// see [`super::serves`]), with the reason the driver gives. A gun's driver
/// stopping because it was unplugged is not worth a line.
fn log_change(old: Option<&GunStatus>, new: &GunStatus) {
    if let Some(mode) = &new.mode
        && old.and_then(|o| o.mode.as_ref()) != Some(mode)
    {
        if mode == "joystick" {
            log::info!("Sinden gun {}: joystick mode", new.player);
        } else {
            log::warn!(
                "Sinden gun {}: {mode} mode, MiSTerStation supports the joystick mode only \
                 (Joystick=1 in the driver's configuration)",
                new.player
            );
        }
    }
    if new.state == "stopped"
        && old.is_none_or(|o| o.state != "stopped")
        && new.device.as_deref().is_none_or(Path::exists)
    {
        log::warn!(
            "Sinden gun {}: its driver stopped ({}), the Sinden is disabled",
            new.player,
            new.error.as_deref().unwrap_or("no reason given")
        );
    }
}

/// The USB devices of the guns whose driver is stopped.
fn stopped(guns: &[GunStatus]) -> Vec<PathBuf> {
    guns.iter()
        .filter(|g| g.state == "stopped")
        .filter_map(|g| g.device.clone())
        .collect()
}

/// Applies a message of the subscription to the shared status; when it
/// changes which guns are served, the UI thread is told.
fn apply(message: Message, shared: &SharedRef, notify: &Notifier) {
    let mut s = lock(shared);
    let before = stopped(&s.guns);
    match message {
        Message::Guns(guns) => {
            let guns: Vec<GunStatus> = guns.into_iter().map(canonical).collect();
            for gun in &guns {
                log_change(s.guns.iter().find(|g| g.player == gun.player), gun);
            }
            s.guns = guns;
        }
        Message::Gun(gun) => {
            let gun = canonical(gun);
            if let Some(old) = s.guns.iter_mut().find(|g| g.player == gun.player) {
                log_change(Some(old), &gun);
                *old = gun;
            } else {
                log_change(None, &gun);
                s.guns.push(gun);
            }
            s.guns.sort_by_key(|g| g.player);
        }
        Message::Removed(gun) => s.guns.retain(|g| g.player != gun.player),
        Message::Error(e) => log::warn!("Sinden driver: {e}"),
        Message::Other => {}
    }
    if stopped(&s.guns) != before {
        drop(s);
        notify.rescan();
    }
}

/// Re-logs one line of the driver's standard error under its own target
/// (`core::log` writes the `sinden_driver` records), a line of another
/// form as a warning.
pub fn relog(line: &[u8]) {
    let line = String::from_utf8_lossy(line);
    match protocol::log_record(&line) {
        Some((level, target, message)) => log::log!(target: target, level, "{message}"),
        None if !line.trim().is_empty() => {
            log::log!(target: "sinden_driver", log::Level::Warn, "{line}");
        }
        None => {}
    }
}

/// The private folder of the socket: the first of `dirs` that is (or is
/// made) a folder of this user's, mode 0700.
pub fn private_dir(dirs: &[PathBuf]) -> io::Result<PathBuf> {
    let mut last = io::Error::new(
        io::ErrorKind::NotFound,
        "no folder for the Sinden driver's socket",
    );
    for dir in dirs {
        match make_private(dir) {
            Ok(()) => return Ok(dir.clone()),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn make_private(dir: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    // not a link, ours, nobody else's to read or write
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a private folder", dir.display()),
        ));
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Whether running `program` failed because it is not there or cannot be
/// run (not a fault of a run: no restart).
fn is_missing(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    ) || e.raw_os_error() == Some(libc::ENOEXEC)
}

/// The child and what MiSTerStation holds of it.
struct Running {
    child: Child,
    /// Kept open: the driver stops at its end (MiSTerStation gone).
    stdin: Option<ChildStdin>,
    stderr: ChildStderr,
    lines: Lines,
}

impl Running {
    /// Reads the child's log; `false` at its end (the child exiting).
    fn read_log(&mut self) -> bool {
        let mut buf = [0u8; 4096];
        match self.stderr.read(&mut buf) {
            Ok(0) => false,
            Ok(n) => {
                self.lines.push(&buf[..n], relog);
                true
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => true,
            Err(_) => false,
        }
    }

    /// Stops the driver: `SIGTERM` and the end of its standard input,
    /// its log read until it closes, `SIGKILL` past `wait`, then reaped.
    fn stop(mut self, wait: Duration) {
        let pid = rustix::process::Pid::from_child(&self.child);
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        drop(self.stdin.take());
        let deadline = Instant::now() + wait;
        loop {
            match sys::poll_in(&self.stderr, remaining_ms(deadline)) {
                Ok(true) if self.read_log() => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // its log closed, the deadline passed or the wait failed
                _ => break,
            }
        }
        self.reap(deadline);
    }

    /// Reaps the child (its log ended or it is being stopped): `SIGKILL`
    /// once `deadline` is past. The status is logged.
    fn reap(mut self, deadline: Instant) {
        self.lines.finish(relog);
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => {
                    // its log closed: the process is ending
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => {
                    log::warn!("Sinden driver: still running, killed");
                    let _ = self.child.kill();
                    break self.child.wait().ok();
                }
                Err(_) => break None,
            }
        };
        if let Some(status) = status {
            log::info!("Sinden driver: ended ({status})");
        }
    }
}

/// Runs the driver until stopped or until it ends.
fn run_child(plan: &Plan, shared: &SharedRef, stop: &EventFd, notify: &Notifier) -> End {
    let Some(program) = &plan.program else {
        return End::Missing(not_found(None));
    };
    let dir = match private_dir(&plan.socket_dirs) {
        Ok(dir) => dir,
        Err(e) => {
            log::error!("Sinden driver: no folder for its socket: {e}");
            return End::Failed;
        }
    };
    let socket = dir.join(SOCKET_NAME);
    // a stale socket of a previous run
    let _ = std::fs::remove_file(&socket);
    // watched before the driver starts: its socket cannot be missed
    let watch = match watch_folder(&dir) {
        Ok(fd) => fd,
        Err(e) => {
            log::error!("Sinden driver: inotify: {e}");
            return End::Failed;
        }
    };
    if let Some(parent) = plan.config.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let args = arguments(&plan.config, &socket, &plan.set);
    let mut command = (plan.command)(program, &args);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) if is_missing(&e) => {
            return End::Missing(if e.kind() == io::ErrorKind::NotFound {
                not_found(Some(program))
            } else {
                format!("cannot run {}: {e}", program.display())
            });
        }
        Err(e) => {
            log::error!("Sinden driver: cannot run {}: {e}", program.display());
            return End::Failed;
        }
    };
    log::info!(
        "Sinden driver: started {} (pid {})",
        program.display(),
        child.id()
    );
    let (Some(stdin), Some(stderr)) = (child.stdin.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return End::Failed;
    };
    let running = Running {
        child,
        stdin: Some(stdin),
        stderr,
        lines: Lines::default(),
    };
    follow_child(plan, shared, stop, notify, running, &socket, watch)
}

/// `IN_CREATE | IN_ATTRIB | IN_MOVED_TO` on `dir`.
fn watch_folder(dir: &Path) -> io::Result<OwnedFd> {
    let fd = sys::inotify::init()?;
    sys::inotify::add_watch(&fd, dir, 0x0000_0100 | 0x0000_0004 | 0x0000_0080)?;
    Ok(fd)
}

/// The child's loop: its log, its socket appearing, then its status.
fn follow_child(
    plan: &Plan,
    shared: &SharedRef,
    stop: &EventFd,
    notify: &Notifier,
    mut running: Running,
    socket: &Path,
    watch: OwnedFd,
) -> End {
    let deadline = Instant::now() + plan.timing.socket_wait;
    let mut watch = Some(watch);
    let mut sub: Option<(UnixStream, Lines)> = None;
    // the socket appeared but refused (bound, not listening yet)
    let mut refused = false;
    loop {
        let third = match (&watch, &sub) {
            (Some(w), _) => Some(sys::poll_entry(w)),
            (None, Some((s, _))) => Some(sys::poll_entry(s)),
            (None, None) => None,
        };
        let mut fds = vec![sys::poll_entry(stop), sys::poll_entry(&running.stderr)];
        fds.extend(third);
        let timeout = match (&sub, refused) {
            (Some(_), _) => -1,
            (None, true) => remaining_ms(deadline).min(20),
            (None, false) => remaining_ms(deadline),
        };
        let n = match sys::poll(&mut fds, timeout) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                log::error!("Sinden driver: poll: {e}");
                running.stop(plan.timing.stop_wait);
                return End::Failed;
            }
        };
        if fds[0].revents != 0 {
            running.stop(plan.timing.stop_wait);
            return End::Stopped;
        }
        if fds[1].revents != 0 && !running.read_log() {
            running.reap(Instant::now() + plan.timing.stop_wait);
            log::warn!("Sinden driver: stopped by itself");
            return End::Failed;
        }
        let third_ready = fds.get(2).is_some_and(|p| p.revents != 0);
        if let Some(w) = &watch {
            if third_ready {
                let _ = sys::inotify::drain(w, |_| {});
            }
            if third_ready || refused || n == 0 {
                match socket
                    .exists()
                    .then(|| subscribe(socket, plan.timing.request))
                {
                    Some(Ok(stream)) => {
                        watch = None;
                        refused = false;
                        sub = Some((stream, Lines::default()));
                        let mut s = lock(shared);
                        s.phase = Phase::Running { system: false };
                        s.socket = Some(socket.to_path_buf());
                    }
                    Some(Err(_)) => refused = true,
                    None => {}
                }
            }
            if sub.is_none() && Instant::now() >= deadline {
                log::error!(
                    "Sinden driver: no control socket after {} s",
                    plan.timing.socket_wait.as_secs()
                );
                running.stop(plan.timing.stop_wait);
                return End::Failed;
            }
        } else if let Some((stream, lines)) = &mut sub
            && third_ready
            && !read_messages(stream, lines, shared, notify)
        {
            log::warn!("Sinden driver: its control connection closed");
            running.stop(plan.timing.stop_wait);
            return End::Failed;
        }
    }
}
