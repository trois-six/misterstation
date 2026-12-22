//! `mister::menu_core`: not an ES file (platform layer). Loads
//! MiSTerStation's own menu core (the FPGA compositor of
//! `docs/research/mister-fpga-acceleration.md`) in place of the official
//! `menu.rbf`, the install way the study chose: the core has its own file,
//! which Main loads with `load_core` whenever MiSTerStation takes the
//! screen on the official menu; official updates never touch it, and the
//! official menu stays the fallback.
//!
//! * **The file**: [`FILE_NAME`] in the binary's folder (the install
//!   directory, `/media/fat/misterstation/`, where `resources/` is found
//!   too). Never `menu.rbf`, which is Main's and the updaters'.
//! * **When**: [`MenuCore::after_probe`], called by
//!   [`super::framebuffer::FbOwner::acquire`] once the framebuffer is
//!   shown on the menu core (startup, the return from a game, F9 from
//!   Main's menu) and [`super::compositor::probe`] has looked for the
//!   core: when it is not there, the file exists and its last load did
//!   not fail, `load_core <file>`, then an inotify wait on
//!   `/tmp/CORENAME` until Main restarted. Main then hides the
//!   framebuffer again (a new Main starts with it hidden), so the caller
//!   takes the screen once more and probes again.
//! * **A new version** installed while the core runs (Main loads nothing
//!   by itself): the file that came up is recorded in [`LOADED_NAME`], next
//!   to `CORENAME` (`/tmp`, emptied by a reboot as the FPGA is); the first
//!   probe of a process that finds the core running compares the file with
//!   it (size and modification time) and loads the new one. No record (the
//!   core loaded by someone else): left running.
//! * **Bounded**: a load whose core is not detected by the next probe
//!   (Main never restarted, an older or newer ABI, a status block that
//!   never moves) or that started another core than a menu core marks
//!   that file as failed: it is not loaded again until it changes (size,
//!   modification time or inode), and MiSTerStation goes on with the
//!   menu core that runs, exactly as without the file. Another core than
//!   a menu core is replaced by the official menu right away.
//!
//! Free when unused: nothing on a PC (no `FbOwner`); on a MiSTer, one
//! `stat` per screen acquisition on the official menu; when the core
//! already runs, one `stat` and one read of the record per process.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::command::{Command, CommandWriter};
use super::launcher::{self, CoreNameWatcher, WaitResult};
use super::{MisterError, paths};

/// The core's file name, in the binary's folder.
pub const FILE_NAME: &str = "misterstation-menu.rbf";

/// The record of the file whose core runs, in `CORENAME`'s folder.
const LOADED_NAME: &str = "misterstation-menu-core";

/// How long Main may take to load the core and restart once it read the
/// command (the core loads in about a second).
pub const RESTART_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a new Main may take to open its command FIFO after it wrote
/// `CORENAME` (it does in its first input poll).
const FIFO_TIMEOUT: Duration = Duration::from_secs(5);
const FIFO_STEP: Duration = Duration::from_millis(50);

/// Where the core's file is looked for: [`FILE_NAME`] next to the binary
/// (`/media/fat/misterstation/misterstation-menu.rbf` once installed).
pub fn install_path() -> PathBuf {
    Path::new(&crate::core::utils::file_system_util::get_exe_path()).join(FILE_NAME)
}

/// What tells two versions of the file apart without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileId {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
}

impl FileId {
    fn of(m: &fs::Metadata) -> Self {
        Self {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
        }
    }

    /// The line of [`LOADED_NAME`]: without the inode, which exFAT makes up
    /// anew when it forgot the file.
    fn record(&self) -> String {
        format!("{} {}.{:09}", self.len, self.mtime, self.mtime_nsec)
    }
}

/// What the caller of [`MenuCore::after_probe`] does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Go on with the probe's answer.
    Continue,
    /// Main loaded a core and restarted: take the screen again from the
    /// start (the framebuffer is hidden) and probe again.
    Reacquire,
}

/// The automatic load of MiSTerStation's menu core, kept by the screen
/// owner for the life of the process.
#[derive(Debug)]
pub struct MenuCore {
    /// `None`: never loaded.
    path: Option<PathBuf>,
    corename: PathBuf,
    restart_timeout: Duration,
    /// The file loaded, until the next probe tells whether it came up.
    pending: Option<FileId>,
    /// The file whose load failed: not loaded again while unchanged.
    failed: Option<FileId>,
    /// The official menu was loaded once because this core ran while the
    /// CRT output was on: not again in this process.
    crt_switched: bool,
    /// The running core was compared with the file: once per process.
    version_checked: bool,
}

impl MenuCore {
    /// `path`: the core's file (`None`: never loaded); `corename`: Main's
    /// `/tmp/CORENAME`.
    pub fn new(path: Option<PathBuf>, corename: PathBuf) -> Self {
        Self {
            path,
            corename,
            restart_timeout: RESTART_TIMEOUT,
            pending: None,
            failed: None,
            crt_switched: false,
            version_checked: false,
        }
    }

    /// After [`super::compositor::probe`] on the menu core (`detected`:
    /// MiSTerStation's core runs): loads the core when it does not run
    /// (see the module docs). `writer` sends `load_core`.
    ///
    /// `crt`: Main's console is on the analog output
    /// ([`super::crt::detect`]), which only the official menu core shows
    /// (CRT OUTPUT, phase 1): the core is not loaded, and when it runs the
    /// official menu is loaded instead (once per process).
    pub fn after_probe(&mut self, detected: bool, crt: bool, writer: &CommandWriter) -> Next {
        let Some(path) = self.path.as_deref() else {
            return Next::Continue;
        };
        if let Some(id) = self.pending.take() {
            if detected {
                log::info!("MiSTer: menu core {} running", path.display());
                self.version_checked = true;
                if let Err(e) = fs::write(self.corename.with_file_name(LOADED_NAME), id.record()) {
                    log::debug!("MiSTer: menu core not recorded: {e}");
                }
            } else {
                log::warn!(
                    "MiSTer: {} loaded but its compositor was not found (Main did not restart, \
                     another ABI version, or not MiSTerStation's core): staying on the menu core \
                     that runs, not loading it again until the file changes",
                    path.display()
                );
                self.failed = Some(id);
            }
            return Next::Continue;
        }
        if crt {
            if !detected || std::mem::replace(&mut self.crt_switched, true) {
                log::debug!("MiSTer: CRT output, MiSTerStation's menu core not loaded");
                return Next::Continue;
            }
            log::info!("MiSTer: CRT output on: loading the official menu core");
            if let Err(e) = reload_official_menu(&self.corename, writer, self.restart_timeout) {
                log::error!("MiSTer: {e}");
            }
            return Next::Reacquire;
        }
        // the core runs: only a file changed since it was loaded matters
        let running = if detected {
            if std::mem::replace(&mut self.version_checked, true) {
                return Next::Continue;
            }
            match fs::read_to_string(self.corename.with_file_name(LOADED_NAME)) {
                Ok(record) => Some(record),
                Err(_) => return Next::Continue,
            }
        } else {
            None
        };
        if !super::framebuffer::is_mister() {
            return Next::Continue;
        }
        // the file, if any (one stat)
        let Some(id) = fs::metadata(path)
            .ok()
            .filter(fs::Metadata::is_file)
            .map(|m| FileId::of(&m))
        else {
            return Next::Continue;
        };
        if let Some(record) = running {
            if record == id.record() {
                return Next::Continue;
            }
            log::info!("MiSTer: another version of the menu core was installed");
        }
        if self.failed == Some(id) {
            log::debug!(
                "MiSTer: {} failed to load before, official menu core",
                path.display()
            );
            return Next::Continue;
        }
        // Main would cold-reset the board instead of loading it
        if launcher::reboot_pending() {
            log::info!(
                "MiSTer: {} not loaded until the system restarts",
                path.display()
            );
            return Next::Continue;
        }
        let path = path.to_path_buf();
        self.load(&path, id, writer)
    }

    fn load(&mut self, path: &Path, id: FileId, writer: &CommandWriter) -> Next {
        let watcher = match CoreNameWatcher::new(&self.corename).and_then(|w| w.reset().map(|()| w))
        {
            Ok(w) => w,
            Err(e) => {
                log::warn!("MiSTer: menu core not loaded: {e}");
                return Next::Continue;
            }
        };
        log::info!("MiSTer: loading the menu core {}", path.display());
        let sent = match writer.send_unconfirmed(&Command::LoadCore(path.to_path_buf())) {
            Ok(s) => s,
            // nothing was sent: tried again at the next acquisition
            Err(e) => {
                log::warn!("MiSTer: menu core not loaded: {e}");
                return Next::Continue;
            }
        };
        // whatever happens now, the next probe tells whether it came up
        self.pending = Some(id);
        match launcher::wait_restart(&watcher, &sent, self.restart_timeout) {
            Ok(WaitResult::Ready(core)) if core == paths::MENU_CORE_NAME => {}
            Ok(WaitResult::Ready(core)) => {
                log::warn!(
                    "MiSTer: {} started core \"{core}\", not a menu core: loading the official menu, \
                     not loading the file again until it changes",
                    path.display()
                );
                self.pending = None;
                self.failed = Some(id);
                load_official_menu(&watcher, writer, self.restart_timeout);
            }
            Ok(WaitResult::Timeout) => log::warn!(
                "MiSTer: Main did not restart with {} (file unreadable or failed to load)",
                path.display()
            ),
            Ok(WaitResult::Interrupted) => {}
            Err(e) => log::warn!("MiSTer: waiting for the menu core: {e}"),
        }
        Next::Reacquire
    }
}

/// After a load started another core: `load_core menu.rbf` (Main's own
/// name for the official menu), once the new Main reads its FIFO.
fn load_official_menu(watcher: &CoreNameWatcher, writer: &CommandWriter, timeout: Duration) {
    if let Err(e) = official_menu(watcher, writer, timeout) {
        log::error!("MiSTer: {e}");
    }
}

/// `load_core menu.rbf`, then the wait until Main restarted with the menu
/// core: Main reads `MiSTer.ini` again (CRT OUTPUT's change), and the
/// official menu runs.
///
/// # Errors
///
/// Main's FIFO or `CORENAME` could not be used, or the menu did not come
/// back within `timeout`.
pub fn reload_official_menu(
    corename: &Path,
    writer: &CommandWriter,
    timeout: Duration,
) -> Result<(), String> {
    let watcher = CoreNameWatcher::new(corename)
        .and_then(|w| w.reset().map(|()| w))
        .map_err(|e| format!("the official menu not loaded: {e}"))?;
    official_menu(&watcher, writer, timeout)
}

fn official_menu(
    watcher: &CoreNameWatcher,
    writer: &CommandWriter,
    timeout: Duration,
) -> Result<(), String> {
    let start = Instant::now();
    let sent = loop {
        match writer.send_unconfirmed(&Command::LoadCore(PathBuf::from("menu.rbf"))) {
            Ok(s) => break s,
            // the new Main has not opened its FIFO yet
            Err(MisterError::NoReader) if start.elapsed() < FIFO_TIMEOUT => {
                thread::sleep(FIFO_STEP);
            }
            Err(e) => return Err(format!("cannot load the official menu: {e}")),
        }
    };
    // Main writes CORENAME twice as it starts (`SetUARTMode(0)`, then the
    // core's mode): the other core's second write may come first
    for _ in 0..3 {
        match launcher::wait_restart(watcher, &sent, timeout) {
            Ok(WaitResult::Ready(core)) if core == paths::MENU_CORE_NAME => return Ok(()),
            Ok(WaitResult::Ready(_)) => {}
            other => return Err(format!("the official menu did not come back: {other:?}")),
        }
    }
    Err("the official menu did not come back".to_owned())
}

#[cfg(test)]
mod tests;
