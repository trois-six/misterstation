//! MiSTer scripts (`Scripts/*.sh` on Main's storage) listed and run from
//! MiSTerStation's SYSTEM SETTINGS > SCRIPTS, as the Scripts entry of
//! Main_MiSTer's System menu runs them (`menu.cpp`,
//! `MENU_SYSTEM_SUB_SCRIPTS` to `MENU_SCRIPTS_FB2`), without Main's help
//! and without leaving MiSTerStation. Not an ES file. See `docs/porting/mister-system-menus.md`
//! ("SCRIPTS").
//!
//! * [`list`]: a folder as Main's file browser lists it for its Scripts
//!   menu (`ScanDirectory` with the `SH` extension and `SCANO_DIR`, sorted
//!   with `DirentComp`).
//! * [`warning`] / [`remember`]: Main's one-time warning and its "don't
//!   ask again", kept in Main's own `config/script_confirm` (the SD card's
//!   CID), so that both menus agree.
//! * [`wrapper`] and [`agetty_args`]: the script runs on tty2 through
//!   `agetty` and a Bash wrapper, as from Main's menu.
//! * [`session`]: the session's state machine over [`SessionOps`] (the
//!   VT, the child and Main's core name; a fake in the tests); [`run`] is
//!   the real one ([`TtyOps`]).
//!
//! Cost: nothing until SCRIPTS opens (one `readdir` per folder shown, the
//! CID and Main's confirmation file read once per opening). While a script
//! runs, the UI is released as for a game and the GUI thread sleeps in one
//! `poll(2)` on the child's pidfd, the inotify watch of `/tmp/CORENAME`
//! and `/sys/class/tty/tty0/active` (no timer, except the 300 ms that
//! follow a VT switch someone else made); everything is closed when the
//! session ends.

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Seek};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::{Roots, main_root_dir};
use crate::app::mister::launcher::CoreNameWatcher;
use crate::app::mister::{paths, sys};

/// Main's Scripts folder, under its root directory (`SelectFile`'s home
/// on the menu core).
pub const SCRIPTS_DIR: &str = "Scripts";

/// MiSTerStation's own launcher (`resources/mister/misterstation.sh`),
/// left out of the list's top folder: run from here it would only ask the
/// running MiSTerStation to take the screen back.
pub const OWN_SCRIPT: &str = "misterstation.sh";

/// The VT a script runs on (Main's `video_chvt(2)`).
pub const SCRIPT_VT: u32 = 2;

/// The VT MiSTerStation draws on (Main's F9: `video_chvt(1)`).
pub const UI_VT: u32 = 1;

/// The `agetty` Main starts (`execl("/sbin/agetty", ...)`).
pub const AGETTY: &str = "/sbin/agetty";

/// `setsid(1)`, which starts `agetty` in a session of its own (see
/// [`command_line`]).
pub const SETSID: &str = "/usr/bin/setsid";

/// The wrapper's file: ours, not Main's `/tmp/script`.
pub const WRAPPER_NAME: &str = "script";

/// How long a VT switch may take before it counts as refused.
pub const SWITCH_TIMEOUT: Duration = Duration::from_secs(2);

/// How long after a switch away from tty2 made by someone else (Main's F9
/// does `video_chvt(1)`) tty2 is brought back: long enough for Main's own
/// `VT_WAITACTIVE` to have returned (it would otherwise wait for a switch
/// to tty1 until the script ends).
pub const SETTLE: Duration = Duration::from_millis(300);

/// The SD card's CID, which Main compares with its confirmation file.
const CID: &str = "block/mmcblk0/device/cid";

/// Main's confirmation file, under its root directory
/// (`FileSaveConfig("script_confirm", card_cid, 32)`).
const CONFIRM_FILE: &str = "config/script_confirm";

/// The bytes of the CID Main reads and stores (`read(fd, card_cid, 32)`).
pub const CID_LEN: usize = 32;

// ---------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------

/// A row of the SCRIPTS list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The folder's or the script's path.
    pub path: PathBuf,
    /// What Main shows: a folder's name, a script's name without `.sh`
    /// (`get_display_name`).
    pub label: String,
    /// A folder (opened, not run).
    pub folder: bool,
}

/// Main's Scripts folder: `Scripts` under Main's root directory (the SD
/// card, or the USB drive Main uses as its storage).
#[must_use]
pub fn scripts_dir(roots: &Roots) -> PathBuf {
    main_root_dir(roots).join(SCRIPTS_DIR)
}

/// The folders and scripts of `dir` as Main lists them (`ScanDirectory`
/// for the `SH` extension with `SCANO_DIR`), in Main's order
/// ([`main_order`]). `top`: `dir` is the Scripts folder itself, where
/// [`OWN_SCRIPT`] is left out.
///
/// * Hidden entries (a leading `.`) and `System Volume Information` are
///   left out; symbolic links are followed (`stat`).
/// * A file is a script when its last extension is `sh`, ignoring case.
/// * Main quirk kept: `menu.rbf` and the files starting with `menu_20`
///   (its menu core's releases) are never listed, scripts included.
/// * Deviation: Main shows `.zip` files as folders (`SCANO_DIR`, no
///   `SCANO_NOZIP`); a script inside an archive cannot run, so they are
///   left out.
/// * Deviation: no `..` row; B goes back to the parent folder, and the
///   list never goes above the Scripts folder (Main's lets the user walk
///   the whole card).
///
/// # Errors
///
/// `dir` cannot be read.
pub fn list(dir: &Path, top: bool) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for e in fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name();
        let bytes = name.as_bytes();
        if bytes.first() == Some(&b'.') {
            continue;
        }
        let path = e.path();
        // Main stats links and regular files only (other types are skipped)
        let folder = match e.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_file() || t.is_symlink() => match fs::metadata(&path) {
                Ok(m) if m.is_dir() => true,
                Ok(m) if m.is_file() => false,
                _ => continue,
            },
            _ => continue,
        };
        let label = name.to_string_lossy().into_owned();
        if folder {
            if bytes == b"System Volume Information" {
                continue;
            }
            entries.push(Entry {
                path,
                label,
                folder,
            });
            continue;
        }
        if !is_script(bytes) || (top && bytes.eq_ignore_ascii_case(OWN_SCRIPT.as_bytes())) {
            continue;
        }
        // the extension `get_display_name` cuts at the last dot
        let label = match label.rfind('.') {
            Some(dot) => label[..dot].to_owned(),
            None => label,
        };
        entries.push(Entry {
            path,
            label,
            folder,
        });
    }
    entries.sort_by(|a, b| main_order(a, b).then_with(|| a.path.cmp(&b.path)));
    Ok(entries)
}

/// Whether Main lists the file `name` as a script: its last extension is
/// exactly `sh` (ignoring case: Main compares its 3-character extension
/// field `SH\0` with the name's), and it is not one of the files Main's
/// browser always hides.
fn is_script(name: &[u8]) -> bool {
    let lower = name.to_ascii_lowercase();
    // Main quirk kept: the menu core's files are never listed
    if lower == b"menu.rbf" || lower.starts_with(b"menu_20") {
        return false;
    }
    lower
        .iter()
        .rposition(|&b| b == b'.')
        .is_some_and(|dot| &lower[dot + 1..] == b"sh")
}

/// Main's order (`DirentComp`): folders first, then the labels compared
/// ignoring ASCII case over the length of the shorter, where a label whose
/// fourth character from the end is a dot counts without those four
/// (Main quirk kept: `a.bcd` sorts as `a`); with the same start, the
/// shorter first. Equal otherwise (Main then compares date codes, which
/// scripts and folders do not have).
pub fn main_order(a: &Entry, b: &Entry) -> Ordering {
    match (a.folder, b.folder) {
        (true, false) => return Ordering::Less,
        (false, true) => return Ordering::Greater,
        _ => {}
    }
    let key = |label: &str| -> usize {
        let bytes = label.as_bytes();
        let len = bytes.len();
        if len > 4 && bytes[len - 4] == b'.' {
            len - 4
        } else {
            len
        }
    };
    let (la, lb) = (key(&a.label), key(&b.label));
    let len = la.min(lb);
    let (sa, sb) = (&a.label.as_bytes()[..len], &b.label.as_bytes()[..len]);
    let common = sa
        .iter()
        .map(u8::to_ascii_lowercase)
        .cmp(sb.iter().map(u8::to_ascii_lowercase));
    common.then(la.cmp(&lb))
}

// ---------------------------------------------------------------------------
// Main's warning
// ---------------------------------------------------------------------------

/// Whether Main's warning is due (`MENU_SYSTEM_SUB_SCRIPTS`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// "Yes, and don't ask again" was chosen on this SD card (here or in
    /// Main's menu).
    Confirmed,
    /// The warning is shown; `cid` is what "don't ask again" stores (`None`:
    /// the SD card's CID cannot be read, the choice is not offered).
    Ask { cid: Option<[u8; CID_LEN]> },
}

/// The SD card's CID as Main reads it: its first 32 bytes, when the file
/// has that many.
#[must_use]
pub fn card_cid(roots: &Roots) -> Option<[u8; CID_LEN]> {
    let data = fs::read(roots.sys.join(CID)).ok()?;
    data.get(..CID_LEN)?.try_into().ok()
}

/// Main's check: the CID read (32 bytes) and equal to the first 32 bytes
/// of `config/script_confirm` (`FileLoadConfig(.., 32)`: a shorter file
/// compares with zeros after its end).
#[must_use]
pub fn warning(roots: &Roots) -> Warning {
    let cid = card_cid(roots);
    let Some(cid) = cid else {
        return Warning::Ask { cid: None };
    };
    let mut stored = [0u8; CID_LEN];
    let Ok(data) = fs::read(main_root_dir(roots).join(CONFIRM_FILE)) else {
        return Warning::Ask { cid: Some(cid) };
    };
    let n = data.len().min(CID_LEN);
    stored[..n].copy_from_slice(&data[..n]);
    if stored == cid {
        Warning::Confirmed
    } else {
        Warning::Ask { cid: Some(cid) }
    }
}

/// "Yes, and don't ask again": the CID written to Main's
/// `config/script_confirm` (the folder created when missing, as
/// `FileSaveConfig` does).
///
/// # Errors
///
/// The folder or the file cannot be written.
pub fn remember(roots: &Roots, cid: &[u8; CID_LEN]) -> io::Result<()> {
    let path = main_root_dir(roots).join(CONFIRM_FILE);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    super::atomic::write_atomic(&path, cid, None)
}

// ---------------------------------------------------------------------------
// The wrapper and agetty
// ---------------------------------------------------------------------------

/// `s` quoted for Bash (between single quotes).
fn quote(s: &OsStr) -> Vec<u8> {
    let mut out = vec![b'\''];
    for &b in s.as_bytes() {
        if b == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(b);
        }
    }
    out.push(b'\'');
    out
}

/// The wrapper `agetty` runs as the login program on tty2: Main's
/// (`MENU_SCRIPTS_FB`: `LC_ALL`, `HOME`, the script's folder, the script,
/// "Press any key to continue"), with what MiSTerStation needs and Degauss
/// gives:
///
/// * Main bug fixed: the paths are quoted (Main's `cd $(dirname %s)` and
///   `%s` break on a space);
/// * `LAUNCH_ORIGIN_ID=misterstation`, as Degauss sets
///   `LAUNCH_ORIGIN_ID=degauss`: a script may tell who started it;
/// * Ctrl-C stops the script, not the wrapper (`trap : INT`, not inherited
///   by the script): the prompt still shows;
/// * a script that is not executable (a drive whose files have no `x`
///   bit) runs with Bash, as Degauss does, where Main's fails;
/// * a failure is reported ("Script exited with status N"), as Degauss
///   does;
/// * the key is read here (Main reads it itself after `agetty` ended).
#[must_use]
pub fn wrapper(script: &Path, executable: bool) -> Vec<u8> {
    let dir = script.parent().unwrap_or(Path::new("/"));
    let mut out = Vec::new();
    out.extend_from_slice(
        b"#!/bin/bash\n\
          export LC_ALL=en_US.UTF-8\n\
          export HOME=/root\n\
          export LAUNCH_ORIGIN_ID=misterstation\n\
          trap : INT\n\
          cd -- ",
    );
    out.extend(quote(dir.as_os_str()));
    out.push(b'\n');
    if !executable {
        out.extend_from_slice(b"/bin/bash ");
    }
    out.extend(quote(script.as_os_str()));
    out.extend_from_slice(
        b"\n\
          status=$?\n\
          [ \"$status\" -ne 0 ] && echo \"Script exited with status $status\"\n\
          echo \"Press any key to continue\"\n\
          read -r -s -n 1\n",
    );
    out
}

/// Main's `agetty` arguments: root logged in automatically, the wrapper
/// as the login program, no host name, a local line, on tty2, `TERM=linux`.
pub fn agetty_args(wrapper: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-a", "root", "-l"].map(OsString::from).to_vec();
    args.push(wrapper.as_os_str().to_owned());
    args.extend(["--nohostname", "-L", "tty2", "linux"].map(OsString::from));
    args
}

/// The program and arguments that start the script's terminal: `agetty`
/// with [`agetty_args`], through [`SETSID`] when `setsid` is there.
///
/// Main bug fixed: Main forks `agetty` from its own process, which leads
/// no session (`app_restart` forks twice), so `agetty` cannot make tty2
/// its controlling terminal (`TIOCSCTTY` needs a session leader): the
/// script has no controlling terminal, Ctrl-C reaches nothing, and the
/// script stays in Main's process group. From MiSTerStation (`setsid` by
/// `misterstation.sh`) the script would even share MiSTerStation's
/// session and process group. `setsid` (not a group leader here: it calls
/// `setsid()` and `exec`s `agetty` in the same process, so the pidfd
/// follows `agetty`) gives the script tty2 as its controlling terminal
/// and keeps its signals away from MiSTerStation.
#[must_use]
pub fn command_line(wrapper: &Path, setsid: bool) -> (OsString, Vec<OsString>) {
    let args = agetty_args(wrapper);
    if setsid {
        let mut all = vec![OsString::from(AGETTY)];
        all.extend(args);
        (OsString::from(SETSID), all)
    } else {
        (OsString::from(AGETTY), args)
    }
}

// ---------------------------------------------------------------------------
// The session
// ---------------------------------------------------------------------------

/// What the session waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The script's `agetty` (the wrapper) ended.
    ChildExited,
    /// Main rewrote `/tmp/CORENAME`.
    CoreName(String),
    /// The active VT changed (`/sys/class/tty/tty0/active`).
    Vt(Option<u32>),
    /// The wait's time was up.
    Timeout,
    /// A signal interrupted the wait.
    Signal,
    /// Something else woke the wait (another file of `/tmp`).
    Other,
}

/// How a session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The script ended, the menu core runs: the screen is taken again.
    Ended,
    /// The script loaded a core and the menu came back while it still
    /// runs: the screen is taken again, the script goes on unseen on tty2.
    Abandoned,
    /// MiSTerStation is asked to quit (`SIGTERM`).
    Quit,
    /// tty2 could not be brought to the front: the script did not run.
    NotShown,
    /// The script could not be started, or the wait failed.
    Failed(String),
}

/// What the session asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// tty2 to the front again (someone else switched VTs).
    ShowScript,
    /// The session is over.
    Finish(End),
}

/// The session's state while the script runs (see [`session`]).
#[derive(Debug, Default)]
pub struct Machine {
    /// The script loaded a core (`CORENAME` is not `MENU`).
    core: bool,
    /// The script ended while the core ran.
    child_gone: bool,
    /// When tty2 is brought back after someone else's switch.
    settle: Option<Instant>,
}

impl Machine {
    /// How long the next wait may last.
    #[must_use]
    pub fn timeout(&self, now: Instant) -> Option<Duration> {
        self.settle.map(|d| d.saturating_duration_since(now))
    }

    /// The state after `event`, and what to do.
    ///
    /// * The script ending ends the session, unless it loaded a core: the
    ///   session then waits for the menu core, as after a game.
    /// * A core loaded (by the script, or from Main's OSD after F12) is
    ///   waited for; the menu core back ends the session, the script
    ///   possibly still running ([`End::Abandoned`]).
    /// * Main's F9 switches to tty1 (`video_chvt(1)`; Main does not know
    ///   tty2 is ours): tty2 is brought back [`SETTLE`] later.
    /// * A signal that reaches the machine is a request to quit.
    pub fn on(&mut self, event: Event, now: Instant) -> Option<Act> {
        match event {
            Event::Signal => Some(Act::Finish(End::Quit)),
            Event::ChildExited => {
                self.child_gone = true;
                (!self.core).then_some(Act::Finish(End::Ended))
            }
            Event::CoreName(name) if name == paths::MENU_CORE_NAME => {
                // a Main restarted on the menu while the script runs is
                // left alone (F9 shows the framebuffer, on tty1: tty2 is
                // then brought back)
                self.core.then_some(Act::Finish(if self.child_gone {
                    End::Ended
                } else {
                    End::Abandoned
                }))
            }
            Event::CoreName(_) => {
                self.core = true;
                self.settle = None;
                None
            }
            Event::Vt(vt) => {
                if self.core || vt == Some(SCRIPT_VT) {
                    self.settle = None;
                } else if self.settle.is_none() {
                    self.settle = Some(now + SETTLE);
                }
                None
            }
            Event::Timeout => match self.settle {
                Some(due) if now >= due => {
                    self.settle = None;
                    Some(Act::ShowScript)
                }
                _ => None,
            },
            Event::Other => None,
        }
    }
}

/// What a session does to the system (a fake in the tests).
pub trait SessionOps {
    /// The active VT.
    fn active(&mut self) -> Option<u32>;
    /// `VT_ACTIVATE`.
    ///
    /// # Errors
    ///
    /// The request failed.
    fn activate(&mut self, vt: u32) -> io::Result<()>;
    /// Starts `agetty` with the wrapper.
    ///
    /// # Errors
    ///
    /// It could not be started, or its pidfd opened.
    fn spawn(&mut self) -> io::Result<()>;
    /// Waits up to `timeout` (`None`: no limit) for the next event.
    ///
    /// # Errors
    ///
    /// The wait itself failed.
    fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Event>;
}

/// A session: tty2 brought to the front, the script started, then waited
/// for ([`Machine`]), and tty1 brought back. `quit` tells whether a signal
/// was a request to quit; `now` is the clock.
pub fn session(
    ops: &mut dyn SessionOps,
    quit: &dyn Fn() -> bool,
    now: &dyn Fn() -> Instant,
) -> End {
    if !switch_to(ops, SCRIPT_VT, now) {
        log::error!("MiSTer scripts: tty{SCRIPT_VT} could not be brought to the front");
        // whatever is in front, it is not the script's terminal
        switch_to(ops, UI_VT, now);
        return End::NotShown;
    }
    if let Err(e) = ops.spawn() {
        log::error!("MiSTer scripts: cannot start {AGETTY}: {e}");
        switch_to(ops, UI_VT, now);
        return End::Failed(e.to_string());
    }
    let end = drive(ops, quit, now);
    if !switch_to(ops, UI_VT, now) {
        log::warn!("MiSTer scripts: tty{UI_VT} could not be brought back to the front");
    }
    end
}

/// The wait while the script runs.
fn drive(ops: &mut dyn SessionOps, quit: &dyn Fn() -> bool, now: &dyn Fn() -> Instant) -> End {
    let mut machine = Machine::default();
    loop {
        let event = match ops.wait(machine.timeout(now())) {
            Ok(Event::Signal) if !quit() => continue,
            Ok(event) => event,
            Err(e) => {
                log::error!("MiSTer scripts: waiting for the script failed: {e}");
                return End::Failed(e.to_string());
            }
        };
        match machine.on(event, now()) {
            Some(Act::ShowScript) => {
                log::info!("MiSTer scripts: tty{SCRIPT_VT} to the front again");
                if let Err(e) = ops.activate(SCRIPT_VT) {
                    log::warn!("MiSTer scripts: VT_ACTIVATE {SCRIPT_VT}: {e}");
                }
            }
            Some(Act::Finish(end)) => return end,
            None => {}
        }
    }
}

/// Brings `vt` to the front and waits until it is (at most
/// [`SWITCH_TIMEOUT`]); whether it is.
fn switch_to(ops: &mut dyn SessionOps, vt: u32, now: &dyn Fn() -> Instant) -> bool {
    if ops.active() == Some(vt) {
        return true;
    }
    if let Err(e) = ops.activate(vt) {
        log::warn!("MiSTer scripts: VT_ACTIVATE {vt}: {e}");
        return false;
    }
    let deadline = now() + SWITCH_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(now());
        if left.is_zero() {
            return ops.active() == Some(vt);
        }
        match ops.wait(Some(left)) {
            Ok(Event::Vt(Some(v))) if v == vt => return true,
            Ok(Event::Timeout) => return ops.active() == Some(vt),
            Ok(_) => {}
            Err(e) => {
                log::warn!("MiSTer scripts: waiting for tty{vt}: {e}");
                return false;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The real session
// ---------------------------------------------------------------------------

/// The session on the real system: `/dev/tty0` for `VT_ACTIVATE`,
/// `/sys/class/tty/tty0/active` (its `POLLPRI` tells a switch), Main's
/// `CORENAME` watch, `agetty` and its pidfd.
pub struct TtyOps {
    tty0: OwnedFd,
    active: fs::File,
    corename: CoreNameWatcher,
    wrapper: PathBuf,
    child: Option<Child>,
    pidfd: Option<OwnedFd>,
}

impl TtyOps {
    /// Opens what the session waits on (`wrapper`: the wrapper's file).
    ///
    /// # Errors
    ///
    /// `/dev/tty0`, `tty0/active` or the `CORENAME` watch cannot be opened.
    pub fn open(wrapper: PathBuf) -> io::Result<Self> {
        // O_NOCTTY: MiSTerStation leads its session without a terminal
        // (setsid); the console must not become its controlling terminal
        let tty0 = sys::open(Path::new("/dev/tty0"), libc::O_RDONLY | libc::O_NOCTTY)?;
        let active = fs::File::open("/sys/class/tty/tty0/active")?;
        let corename = CoreNameWatcher::new(paths::CORENAME).map_err(io::Error::other)?;
        Ok(Self {
            tty0,
            active,
            corename,
            wrapper,
            child: None,
            pidfd: None,
        })
    }

    /// The script's `agetty`, when it still runs at the end of the session.
    #[must_use]
    pub fn into_child(self) -> Option<Child> {
        self.child
    }

    /// Reaps the child once its pidfd said it ended.
    fn reap(&mut self) -> bool {
        let Some(child) = &mut self.child else {
            return false;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                log::info!("MiSTer scripts: the script's terminal ended ({status})");
                self.child = None;
                self.pidfd = None;
                true
            }
            Ok(None) => false,
            Err(e) => {
                log::warn!("MiSTer scripts: waitpid: {e}");
                self.child = None;
                self.pidfd = None;
                true
            }
        }
    }
}

impl SessionOps for TtyOps {
    fn active(&mut self) -> Option<u32> {
        // sysfs: read from the start again, which also re-arms POLLPRI
        let mut text = String::new();
        self.active.rewind().ok()?;
        self.active.read_to_string(&mut text).ok()?;
        crate::app::mister::framebuffer::parse_vt(&text)
    }

    fn activate(&mut self, vt: u32) -> io::Result<()> {
        crate::core::sys::kd::vt_activate(&self.tty0, vt)
    }

    fn spawn(&mut self) -> io::Result<()> {
        let (program, args) = command_line(&self.wrapper, Path::new(SETSID).exists());
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Ctrl-C and Ctrl-\ as from Main's menu, whatever MiSTerStation
        // inherited (agetty hands its own dispositions to the login
        // program)
        let child = {
            let _interrupts = crate::core::sys::signal::DefaultInterrupts::new();
            command.spawn()?
        };
        log::info!("MiSTer scripts: {AGETTY} started (pid {})", child.id());
        let pidfd = i32::try_from(child.id())
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .ok_or(rustix::io::Errno::SRCH)
            .and_then(|p| rustix::process::pidfd_open(p, rustix::process::PidfdFlags::empty()));
        self.child = Some(child);
        match pidfd {
            Ok(fd) => self.pidfd = Some(fd),
            Err(e) => {
                // it ended already (and was not reaped yet) or the kernel
                // has no pidfd: the session cannot wait for it
                if !self.reap() {
                    return Err(io::Error::from(e));
                }
            }
        }
        Ok(())
    }

    fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Event> {
        let ms = timeout.map_or(-1, |t| {
            i32::try_from(t.as_millis().max(1)).unwrap_or(i32::MAX)
        });
        let entry = |fd: Option<std::os::fd::BorrowedFd<'_>>, events: i16| libc::pollfd {
            fd: fd.map_or(-1, |f| f.as_raw_fd()),
            events,
            revents: 0,
        };
        let mut fds = [
            entry(self.pidfd.as_ref().map(AsFd::as_fd), libc::POLLIN),
            entry(Some(self.corename.as_fd()), libc::POLLIN),
            entry(Some(self.active.as_fd()), libc::POLLPRI | libc::POLLERR),
        ];
        match crate::core::sys::poll(&mut fds, ms) {
            Ok(0) => return Ok(Event::Timeout),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(Event::Signal),
            Err(e) => return Err(e),
        }
        if fds[0].revents != 0 && self.reap() {
            return Ok(Event::ChildExited);
        }
        if fds[1].revents != 0
            && self.corename.changed().map_err(io::Error::other)?
            && let Some(core) = self.corename.current()
        {
            return Ok(Event::CoreName(core));
        }
        if fds[2].revents != 0 {
            return Ok(Event::Vt(self.active()));
        }
        Ok(Event::Other)
    }
}

// ---------------------------------------------------------------------------
// Running a script
// ---------------------------------------------------------------------------

thread_local! {
    /// A script left running at the end of its session
    /// ([`End::Abandoned`]): its `agetty` and the script's label, reaped
    /// when the list opens again or another script is chosen.
    static BACKGROUND: std::cell::RefCell<Option<(Child, String)>> =
        const { std::cell::RefCell::new(None) };
}

/// The label of the script still running from an earlier session, if any
/// (reaped when it ended). Another one does not start meanwhile: two
/// terminals would share tty2.
#[must_use]
pub fn still_running() -> Option<String> {
    BACKGROUND.with(|b| {
        let mut b = b.borrow_mut();
        let (child, label) = b.as_mut()?;
        if let Ok(None) = child.try_wait() {
            Some(label.clone())
        } else {
            *b = None;
            None
        }
    })
}

/// Writes the wrapper for `script` to `wrapper` (mode `0700`, root's).
fn write_wrapper(path: &Path, script: &Path) -> io::Result<()> {
    // a script whose bits cannot be read runs directly, as from Main's menu
    let executable = fs::metadata(script).map_or(true, |m| m.permissions().mode() & 0o111 != 0);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let _ = fs::remove_file(path);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(path)?;
    io::Write::write_all(&mut file, &wrapper(script, executable))
}

/// Runs `script` on tty2 and waits for it ([`session`] on the real
/// system). The UI must be released already (the console in text mode,
/// see `file_data::run_console_session`); `quit` tells whether a signal
/// was a request to quit.
pub fn run(script: &Path, label: &str, quit: &dyn Fn() -> bool) -> End {
    log::info!("MiSTer scripts: running {}", script.display());
    let wrapper = Path::new(paths::MGL_DIR).join(WRAPPER_NAME);
    if let Err(e) = write_wrapper(&wrapper, script) {
        log::error!("MiSTer scripts: cannot write {}: {e}", wrapper.display());
        return End::Failed(e.to_string());
    }
    let mut ops = match TtyOps::open(wrapper) {
        Ok(ops) => ops,
        Err(e) => {
            log::error!("MiSTer scripts: cannot watch the console: {e}");
            return End::Failed(e.to_string());
        }
    };
    let end = session(&mut ops, quit, &Instant::now);
    log::info!("MiSTer scripts: session ended ({end:?})");
    if let Some(child) = ops.into_child() {
        BACKGROUND.with(|b| *b.borrow_mut() = Some((child, label.to_owned())));
    }
    end
}

#[cfg(test)]
mod tests;
