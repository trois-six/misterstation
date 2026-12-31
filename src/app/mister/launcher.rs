//! `mister::launcher`: not an ES file (platform layer).
//!
//! The MiSTer replacement of the `runSystemCommand(command)` step of
//! `FileData::launchGame` (`es-app/src/FileData.cpp`). The rest of
//! `launchGame` stays as ES does it; in MiSTer mode the sequence is:
//!
//! | ES `launchGame` | MiSTer mode |
//! |---|---|
//! | `AudioManager/VolumeControl/InputManager::deinit`, `window->deinit()` | same, then drop the display platform (unmaps `/dev/fb0`, closes evdev) and [`FbOwner::release_for_core`] |
//! | expand `%ROM%`, `%BASENAME%`, `%ROM_RAW%` in `<command>` | [`MisterSpec::plan_on`]: `<mister>` slot → MGL (or the `.mra` itself) |
//! | `Scripting::fireEvent("game-start", rom, basename, name)` | same |
//! | `runSystemCommand(command)` (blocks until the emulator exits) | [`Launcher::launch`] then [`Launcher::wait_until_menu_and_clean`] (the MGL removed once the menu core is back) |
//! | `Scripting::fireEvent("game-end")` | same |
//! | `window->init()`, `InputManager/VolumeControl::init` | [`FbOwner::acquire`], recreate the platform, then same |
//! | `playcount`/`lastplayed` update, `onMetaDataSavePoint` | same, when the core started |
//!
//! What happens on the MiSTer side: `load_core` makes Main load the
//! bitstream and `app_restart` itself (`fpga_io.cpp`): fork, `setsid`,
//! `execl` of a new Main with the core and MGL paths. Our process is not a
//! child of Main and survives; the new Main hides the Linux framebuffer
//! (fresh state) and writes `/tmp/CORENAME`. We then sleep in `poll(2)` on
//! an inotify descriptor watching `/tmp` until `CORENAME` reads `MENU`
//! again (cold reset, OSD core browser, `load_core menu.rbf`, ...): no busy
//! loop, no memory beyond what the caller kept.
//!
//! [`FbOwner::release_for_core`]: super::framebuffer::FbOwner::release_for_core
//! [`FbOwner::acquire`]: super::framebuffer::FbOwner::acquire

use std::ffi::OsString;
use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::command::{Command, CommandWriter, SentCommand};
use super::core_variants;
use super::cores::{self, Storage};
use super::mgl::{self, Mgl, MglOption, PathStyle};
use super::spec::{LaunchPlan, MisterSpec};
use super::{MisterError, Result, paths, sys};
use crate::core::input_manager::light_guns::GunKind;
use crate::core::input_manager::sysfs::MainGun;
use crate::core::sys::inotify;

/// Watches `/tmp/CORENAME` with inotify (on its directory: Main rewrites
/// the file with `fopen("w")` on every start).
pub struct CoreNameWatcher {
    fd: OwnedFd,
    path: PathBuf,
    file: OsString,
}

/// The inotify descriptor, for a wait on several sources (`poll(2)`):
/// readable when an event is pending, which [`CoreNameWatcher::changed`]
/// then reads.
impl std::os::fd::AsFd for CoreNameWatcher {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// Result of a wait on [`CoreNameWatcher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitResult {
    /// The condition holds; the core name read.
    Ready(String),
    Timeout,
    /// A signal interrupted the wait (check your quit flag).
    Interrupted,
}

impl CoreNameWatcher {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let dir = path.parent().unwrap_or(Path::new("/")).to_path_buf();
        let file = path
            .file_name()
            .ok_or_else(|| MisterError::InvalidCommand(format!("bad path {}", path.display())))?
            .to_os_string();
        let fd = inotify::init().map_err(|e| MisterError::io("inotify_init1", e))?;
        inotify::add_watch(&fd, &dir, libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO)
            .map_err(|e| MisterError::io(format!("inotify_add_watch {}", dir.display()), e))?;
        Ok(Self { fd, path, file })
    }

    /// Current core name, if the file exists.
    pub fn current(&self) -> Option<String> {
        super::framebuffer::read_core_name(&self.path)
    }

    /// Reads pending events; true when one was about our file.
    fn drain(&self) -> Result<bool> {
        let mut hit = false;
        inotify::drain(&self.fd, |ev| {
            // events were lost: ours may be one of them
            if ev.name == self.file.as_bytes() || ev.mask & libc::IN_Q_OVERFLOW != 0 {
                hit = true;
            }
        })
        .map_err(|e| MisterError::io("read inotify", e))?;
        Ok(hit)
    }

    /// Discards events received so far.
    pub fn reset(&self) -> Result<()> {
        self.drain().map(|_| ())
    }

    /// Whether the file was rewritten since the last call (or
    /// [`Self::reset`]); never blocks.
    pub fn changed(&self) -> Result<bool> {
        self.drain()
    }

    /// Waits until the file is rewritten (next write after this call or
    /// after [`Self::reset`]); returns its content.
    pub fn wait_write(&self, timeout: Option<Duration>) -> Result<WaitResult> {
        self.wait(timeout, |_| true, false)
    }

    /// Waits until the core name satisfies `pred`; checks the current
    /// content first.
    pub fn wait_until(
        &self,
        timeout: Option<Duration>,
        pred: impl Fn(&str) -> bool,
    ) -> Result<WaitResult> {
        self.wait(timeout, pred, true)
    }

    fn wait(
        &self,
        timeout: Option<Duration>,
        pred: impl Fn(&str) -> bool,
        check_first: bool,
    ) -> Result<WaitResult> {
        if check_first && let Some(c) = self.current().filter(|c| pred(c)) {
            return Ok(WaitResult::Ready(c));
        }
        let deadline = timeout.map(|t| Instant::now() + t);
        loop {
            let remaining = match deadline {
                None => None,
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        return Ok(WaitResult::Timeout);
                    }
                    Some(
                        i32::try_from((d - now).as_millis())
                            .unwrap_or(i32::MAX)
                            .max(1),
                    )
                }
            };
            match sys::poll_in(&self.fd, remaining) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(e) if e.raw_os_error() == Some(libc::EINTR) => {
                    // a SIGHUP reloads the game lists once the game is
                    // over: it does not take the screen from the core
                    if crate::app::es_main::reload_requested() {
                        continue;
                    }
                    return Ok(WaitResult::Interrupted);
                }
                Err(e) => return Err(MisterError::io("poll inotify", e)),
            }
            if self.drain()?
                && let Some(c) = self.current().filter(|c| pred(c))
            {
                return Ok(WaitResult::Ready(c));
            }
        }
    }
}

/// How long a launch waits for Main to read a `load_core` it has not read
/// yet (Main busy on a slow card) before giving up; see
/// [`Launcher::launch_target`].
pub const MAX_UNREAD_WAIT: Duration = Duration::from_secs(300);

/// After a `load_core` was written (`sent`, `watcher` reset before):
/// waits until Main restarted (rewrote `CORENAME`). While Main has not
/// read the command the wait goes on, up to [`MAX_UNREAD_WAIT`]; once it
/// has, it gets one more `step`. [`WaitResult::Timeout`] when it gave up.
pub(super) fn wait_restart(
    watcher: &CoreNameWatcher,
    sent: &SentCommand,
    step: Duration,
) -> Result<WaitResult> {
    wait_restart_with(|step| watcher.wait_write(Some(step)), sent, step)
}

/// [`wait_restart`], `wait_step` waiting one `step` for the restart
/// ([`WaitResult::Timeout`]: the step passed without it). The steps are
/// counted, not timed: a test passes them at will, with no clock to race.
fn wait_restart_with(
    mut wait_step: impl FnMut(Duration) -> Result<WaitResult>,
    sent: &SentCommand,
    step: Duration,
) -> Result<WaitResult> {
    let mut waited = Duration::ZERO;
    let mut read_seen = false;
    loop {
        match wait_step(step)? {
            WaitResult::Timeout => {}
            done => return Ok(done),
        }
        waited += step;
        let read = sent.read_by_main()?;
        if (read && (read_seen || waited == step)) || waited >= MAX_UNREAD_WAIT {
            return Ok(WaitResult::Timeout);
        }
        if read {
            read_seen = true;
        } else {
            log::warn!(
                "MiSTer: Main has not read load_core after {} s, still waiting",
                waited.as_secs()
            );
        }
    }
}

/// Settings of [`Launcher`].
#[derive(Debug, Clone)]
pub struct LauncherConfig {
    /// Where MGL files are written. A launch's MGL is removed once the
    /// menu core is back ([`Launcher::wait_until_menu_and_clean`]): Main
    /// reads it after its restart, and again whenever the user switches
    /// INI files while the core runs.
    pub mgl_dir: PathBuf,
    pub path_style: PathStyle,
    pub storage: Storage,
    pub corename: PathBuf,
    /// Check that the core is installed before asking Main (Main would only
    /// show "No rbf found!" and stay on the menu).
    pub check_installed: bool,
    /// How long Main may take to load the core and restart.
    pub start_timeout: Duration,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            mgl_dir: PathBuf::from(paths::MGL_DIR),
            path_style: PathStyle::Absolute,
            storage: Storage::default(),
            corename: PathBuf::from(paths::CORENAME),
            check_installed: true,
            start_timeout: Duration::from_secs(20),
        }
    }
}

/// What [`Launcher::launch`] achieved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchOutcome {
    /// Main restarted with core `core` (as written in `/tmp/CORENAME`).
    Started { core: String, loaded: PathBuf },
}

/// Launches games on MiSTer cores.
#[derive(Debug, Clone, Default)]
pub struct Launcher {
    pub cfg: LauncherConfig,
    pub writer: CommandWriter,
}

impl Launcher {
    /// Plans the launch of `rom` and writes the MGL if one is needed;
    /// returns the path to give to `load_core`.
    #[cfg(test)]
    pub fn prepare(&self, spec: &MisterSpec, rom: &Path) -> Result<PathBuf> {
        self.prepare_with(spec, rom, &GameChoice::default())
    }

    /// [`Self::prepare`] with the game's choices (Batocera's per-game and
    /// per-system core and options), see [`plan_with`].
    pub fn prepare_with(
        &self,
        spec: &MisterSpec,
        rom: &Path,
        choice: &GameChoice,
    ) -> Result<PathBuf> {
        let file = self.cfg.mgl_dir.join(mgl_file_name(rom));
        self.prepare_to(spec, rom, choice, &file, true)
    }

    /// The launch of `rom`: what `load_core` receives, or the MGL to
    /// write for it. Nothing is written.
    ///
    /// # Errors
    ///
    /// The file cannot be launched ([`plan_with`]), or its core is not
    /// installed.
    pub fn plan(&self, spec: &MisterSpec, rom: &Path, choice: &GameChoice) -> Result<LaunchPlan> {
        let storage = &self.cfg.storage;
        let checked = self.cfg.check_installed;
        let fat = checked.then_some(storage.fat.as_path());
        let plan = plan_with(spec, rom, self.cfg.path_style, choice, fat)?;
        if !checked {
            return Ok(plan);
        }
        match &plan {
            LaunchPlan::Direct(path) => {
                let is_ext = |ext: &str| {
                    path.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
                };
                // the core an `.mra` or `.mgl` names, looked up as Main
                // will (a missing one fails at once, not after Main's "No
                // rbf found!" behind the released screen)
                let fat = &storage.fat;
                if (is_ext("mra") && cores::resolve_mra_rbf(path, fat).is_none())
                    || (is_ext("mgl") && cores::resolve_mgl_rbf(path, fat).is_none())
                {
                    return Err(MisterError::CoreNotFound(format!(
                        "core of {}",
                        path.display()
                    )));
                }
            }
            LaunchPlan::Mgl(mgl) => {
                if storage.resolve_rbf(&mgl.rbf).is_none() {
                    return Err(MisterError::CoreNotFound(mgl.rbf.clone()));
                }
            }
        }
        Ok(plan)
    }

    /// Plans the launch; an MGL is written to `file` (in the MGL folder,
    /// whose older MGLs are removed, with `clean`).
    fn prepare_to(
        &self,
        spec: &MisterSpec,
        rom: &Path,
        choice: &GameChoice,
        file: &Path,
        clean: bool,
    ) -> Result<PathBuf> {
        match self.plan(spec, rom, choice)? {
            LaunchPlan::Direct(path) => Ok(path),
            LaunchPlan::Mgl(mgl) => {
                // a light gun launch: the guns' maps and the core's gun
                // options, when missing
                if !choice.guns.is_empty()
                    && let Some(set) = mgl.setname.as_deref()
                    && super::light_gun::gun_setname(&mgl.rbf).as_deref() == Some(set)
                {
                    let _written =
                        super::light_gun::write_missing(&self.cfg.storage.fat, set, &choice.guns);
                    // before `load_core`: the new Main reads the maps
                    let _filled = super::light_gun::fill_osd(&self.cfg.storage.fat, &choice.guns);
                    #[cfg(any(feature = "mister-system", test))]
                    if !choice.gun_ports.is_empty() {
                        super::system::gun_players::write(
                            &self.cfg.storage.fat,
                            set,
                            &choice.gun_ports,
                        );
                    }
                }
                let xml = mgl.to_xml()?;
                if clean {
                    write_mgl(&self.cfg.mgl_dir, file, &xml)?;
                } else {
                    let dir = file.parent().unwrap_or(Path::new("/"));
                    fs::create_dir_all(dir)
                        .map_err(|e| MisterError::io(format!("create {}", dir.display()), e))?;
                    crate::core::utils::file_system_util::write_file_atomic(
                        &file.to_string_lossy(),
                        xml.as_bytes(),
                    )
                    .map_err(|e| MisterError::io(format!("write {}", file.display()), e))?;
                }
                Ok(file.to_path_buf())
            }
        }
    }

    /// Prepares the startup game (Batocera's LAUNCH THIS GAME AT STARTUP):
    /// its MGL is written to `file`, a lasting place (the MGL folder
    /// is emptied on every launch and `/tmp` does not survive a reboot).
    /// Returns the path [`Self::launch_target`] loads at boot.
    pub fn prepare_startup(
        &self,
        spec: &MisterSpec,
        rom: &Path,
        choice: &GameChoice,
        file: &Path,
    ) -> Result<PathBuf> {
        self.prepare_to(spec, rom, choice, file, false)
    }

    /// Loads the core for `rom` and waits until Main restarted with it.
    ///
    /// The caller has released the display (see the module docs); on error
    /// nothing changed on the MiSTer side and the caller reacquires the
    /// screen with [`super::framebuffer::FbOwner::acquire`].
    #[cfg(test)]
    pub fn launch(&self, spec: &MisterSpec, rom: &Path) -> Result<LaunchOutcome> {
        self.launch_with(spec, rom, &GameChoice::default())
    }

    /// [`Self::launch`] with the game's choices (see [`plan_with`]).
    pub fn launch_with(
        &self,
        spec: &MisterSpec,
        rom: &Path,
        choice: &GameChoice,
    ) -> Result<LaunchOutcome> {
        // a save state chosen for this game (Batocera's save-state picker)
        let state_load = take_state_load(rom);
        let target = self.prepare_with(spec, rom, choice)?;
        let outcome = self.launch_target(&target)?;
        if let Some(load) = state_load {
            let LaunchOutcome::Started { core, .. } = &outcome;
            if let Err(e) = send_state_load(core, load.slot) {
                log::error!("MiSTer: loading save state {} failed: {e}", load.slot);
            }
        }
        Ok(outcome)
    }

    /// `load_core` of a prepared target (an MGL, `.mra` or `.rbf`), then
    /// the wait until Main restarted with it.
    pub fn launch_target(&self, target: &Path) -> Result<LaunchOutcome> {
        self.launch_target_with(target, |watcher, step| watcher.wait_write(Some(step)))
    }

    /// [`Self::launch_target`], `wait_step` waiting one start timeout for
    /// Main's restart (see [`wait_restart_with`]).
    fn launch_target_with(
        &self,
        target: &Path,
        mut wait_step: impl FnMut(&CoreNameWatcher, Duration) -> Result<WaitResult>,
    ) -> Result<LaunchOutcome> {
        // Main would cold-reset the board instead of loading the core
        if reboot_pending() {
            return Err(MisterError::RebootPending);
        }
        let target = target.to_path_buf();
        let watcher = CoreNameWatcher::new(&self.cfg.corename)?;
        watcher.reset()?;
        log::info!("MiSTer: loading {}", target.display());
        let sent = self
            .writer
            .send_unconfirmed(&Command::LoadCore(target.clone()))?;
        // Quality fix: Main reading `load_core` late (a busy SD card) was
        // a failed launch, and the UI took the screen back while Main went
        // on loading the core. Once written, the command is Main's
        // (`wait_restart`): while Main has not read it, the wait goes on
        // (up to MAX_UNREAD_WAIT); once it has, it gets one more start
        // timeout.
        let wait_step = |step| wait_step(&watcher, step);
        match wait_restart_with(wait_step, &sent, self.cfg.start_timeout)? {
            WaitResult::Ready(core) => {
                log::info!("MiSTer: core \"{core}\" started");
                Ok(LaunchOutcome::Started {
                    core,
                    loaded: target,
                })
            }
            WaitResult::Interrupted => Err(MisterError::Timeout(
                "core start (interrupted by a signal)".to_string(),
            )),
            WaitResult::Timeout => Err(MisterError::Timeout(format!(
                "Main to load {} (core missing or failed to load)",
                target.display()
            ))),
        }
    }

    /// Sleeps until the menu core is running again. `None` waits forever.
    pub fn wait_until_menu(&self, timeout: Option<Duration>) -> Result<WaitResult> {
        CoreNameWatcher::new(&self.cfg.corename)?
            .wait_until(timeout, |c| c == paths::MENU_CORE_NAME)
    }

    /// [`Self::wait_until_menu`] after a launch, then the removal of the
    /// MGL the launch wrote in [`LauncherConfig::mgl_dir`], once the menu
    /// core is back.
    ///
    /// Not earlier: Main reads the MGL when `load_core` arrives
    /// (`xml_load`), then the new Main parses it again in `user_io_init`
    /// (`mgl_parse`, before it writes `CORENAME`), and while the core runs
    /// `user_io_set_ini` (switching INI files from the OSD or with the
    /// keyboard) reloads the core with the same MGL path (`core_path`).
    /// The menu core is started without it (`fpga_load_rbf("menu.rbf")`):
    /// from then on nothing refers to the file. A wait that ends otherwise
    /// (a signal, an error) keeps the file, which the next launch removes.
    /// Targets outside the MGL folder (`.mra`, the user's `.mgl`, the
    /// startup game's lasting MGL) are never removed.
    pub fn wait_until_menu_and_clean(
        &self,
        outcome: &LaunchOutcome,
        timeout: Option<Duration>,
    ) -> Result<WaitResult> {
        let result = self.wait_until_menu(timeout)?;
        if matches!(result, WaitResult::Ready(_)) {
            let LaunchOutcome::Started { loaded, .. } = outcome;
            self.remove_launch_mgl(loaded);
        }
        Ok(result)
    }

    /// Removes `loaded` when it is an MGL this launcher wrote (in
    /// [`LauncherConfig::mgl_dir`]).
    fn remove_launch_mgl(&self, loaded: &Path) {
        let ours = loaded.parent() == Some(self.cfg.mgl_dir.as_path())
            && loaded.extension().is_some_and(|e| e == "mgl");
        if !ours {
            return;
        }
        match fs::remove_file(loaded) {
            Ok(()) => log::debug!("MiSTer: removed {}", loaded.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("MiSTer: cannot remove {}: {e}", loaded.display()),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: [`reboot_pending`]'s answer on this thread (`None`: the
    /// system's).
    static TEST_REBOOT_PENDING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether a system update replaced Main_MiSTer or its menu core
/// (`mister::system::update::reboot_pending`, feature `mister-system`):
/// until the system restarts, no MGL or core may be loaded (Main would
/// cold-reset the board), and the UI offers the restart instead. One
/// atomic load; always false without the system menus.
pub fn reboot_pending() -> bool {
    #[cfg(test)]
    if let Some(pending) = TEST_REBOOT_PENDING.with(std::cell::Cell::get) {
        return pending;
    }
    #[cfg(any(feature = "mister-system", test))]
    {
        super::system::update::reboot_pending()
    }
    #[cfg(not(any(feature = "mister-system", test)))]
    {
        false
    }
}

/// Tests: makes [`reboot_pending`] true (on this thread) or back to the
/// system's answer.
#[cfg(test)]
pub fn set_reboot_pending_for_tests(pending: bool) {
    TEST_REBOOT_PENDING.with(|p| p.set(pending.then_some(true)));
}

/// Tests: [`reboot_pending`]'s answer on this thread, whatever the
/// process-wide flag other tests may have set (`None`: the system's).
#[cfg(test)]
pub fn force_reboot_pending_for_tests(answer: Option<bool>) {
    TEST_REBOOT_PENDING.with(|p| p.set(answer));
}

/// `<rom stem>.mgl`, made safe for a file name and bounded in length.
pub fn mgl_file_name(rom: &Path) -> String {
    let stem = rom
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = String::with_capacity(stem.len().min(120) + 4);
    for c in stem.chars() {
        if out.len() + c.len_utf8() > 120 {
            break;
        }
        out.push(if c.is_control() || c == '/' { '_' } else { c });
    }
    let out = out.trim().trim_start_matches('.');
    let out = if out.is_empty() { "game" } else { out };
    format!("{out}.mgl")
}

/// Writes `xml` to `file` (inside `dir`), removing older MGLs of `dir`.
fn write_mgl(dir: &Path, file: &Path, xml: &str) -> Result<()> {
    fs::create_dir_all(dir).map_err(|e| MisterError::io(format!("create {}", dir.display()), e))?;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p != file && p.extension().is_some_and(|x| x == "mgl") {
                let _ = fs::remove_file(p);
            }
        }
    }
    // replaced atomically: Main_MiSTer never reads a half-written MGL
    let path = file.to_string_lossy();
    crate::core::utils::file_system_util::write_file_atomic(&path, xml.as_bytes())
        .map_err(|e| MisterError::io(format!("write {}", file.display()), e))
}

/// The first Main_MiSTer release applying the `<option>`s of an MGL
/// (`MiSTer_20261203`, from Main's commit e8e915a of 2026-10-19), as the
/// `$VER:` date of its executable (`yymmdd`). An older Main reads the MGL
/// and ignores its options: the core starts with its saved settings.
pub const MAIN_WITH_MGL_OPTIONS: &str = "261203";

/// Whether the Main_MiSTer of `version` (the `$VER:` date of its
/// executable, see `system::info::main_version`) ignores an MGL's
/// `<option>`s: a `yymmdd` date before [`MAIN_WITH_MGL_OPTIONS`]. An
/// unknown version, or one that is not such a date (a custom build), is
/// trusted.
#[must_use]
pub fn main_ignores_mgl_options(version: Option<&str>) -> bool {
    version.is_some_and(|v| {
        v.len() == MAIN_WITH_MGL_OPTIONS.len()
            && v.bytes().all(|b| b.is_ascii_digit())
            && v < MAIN_WITH_MGL_OPTIONS
    })
}

/// The options `spec` sets at every launch of its games (its `<option>`s
/// without `default="1"`: the Neo Geo systems' "System Type") that the
/// Main_MiSTer of `version` would ignore: all of them when it predates
/// [`MAIN_WITH_MGL_OPTIONS`] (the game would start in the mode saved in
/// the core's menu), else none. Games loaded directly (`mode="direct"`)
/// have no MGL options.
#[must_use]
pub fn options_ignored_by_main<'a>(
    spec: &'a MisterSpec,
    version: Option<&str>,
) -> Vec<&'a MglOption> {
    if spec.mode != super::spec::LaunchMode::Mgl || !main_ignores_mgl_options(version) {
        return Vec::new();
    }
    spec.options.iter().filter(|o| !o.default).collect()
}

/// The installed Main_MiSTer's version (`$VER:` of `/media/fat/MiSTer`,
/// read once and cached while the file is unchanged: one `stat` per
/// call after the first); `None` without the system integration
/// (`mister-system`), which reads it.
#[must_use]
pub fn installed_main_version() -> Option<String> {
    #[cfg(any(feature = "mister-system", test))]
    {
        super::system::info::main_version(&Path::new(paths::MEDIA_FAT).join("MiSTer"))
    }
    #[cfg(not(any(feature = "mister-system", test)))]
    {
        None
    }
}

/// A game's choices for its MGL (Batocera's per-game and per-system core
/// and options).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameChoice {
    /// The core choice (`mgl::Mgl::set_core`): `""` or `auto` keeps the
    /// system's.
    pub core: String,
    /// The MGL options of the game (`custom_features::mister_options`).
    pub options: Vec<MglOption>,
    /// A light gun game launched while light guns Main_MiSTer knows are
    /// plugged in (`gun_manager::main_guns`): what they are and their USB
    /// ids, whose input maps are written when missing. A Sinden makes the
    /// core's Sinden build, when installed, replace it
    /// ([`sinden_reference`]); any other gun keeps the official core.
    /// Either way under its own settings name and files
    /// ([`super::light_gun`]). Empty: not a light gun launch.
    pub guns: Vec<MainGun>,
    /// With `guns`: the guns' USB ports in the order chosen in LIGHTGUNS
    /// (`gun_manager::ordered_gun_ports`), written for Main before the
    /// launch (`system::gun_players`). Empty: no order chosen, Main gives
    /// the players in the order the guns shoot.
    pub gun_ports: Vec<String>,
    /// With `guns`: the peripheral `gamesdb.xml` names for the game's
    /// gun (`justifier`), for the cores offering several.
    pub gun_type: Option<&'static str>,
    /// The build of the core chosen for the game or its system
    /// ([`super::core_variants`]: a variant's id), `""` for AUTO.
    pub core_variant: String,
    /// AUTO takes the RetroAchievements build first (CORE PREFERENCE).
    pub retroachievements_first: bool,
}

impl GameChoice {
    /// Whether a gun needing the Sinden border is plugged in (the only
    /// guns that take a core's Sinden build).
    #[must_use]
    pub fn has_sinden(&self) -> bool {
        self.guns.iter().any(|g| g.kind == GunKind::Sinden)
    }
}

/// Where the Sinden cores database installs its cores
/// (`_LightGun/<Core>-Sinden_<date>.rbf`).
pub const SINDEN_CORES_DIR: &str = "_LightGun";

/// The `<rbf>` reference of the Sinden build of the core `rbf` names
/// (`_Console/NES` → `_LightGun/NES-Sinden`, the newest
/// `NES-Sinden_<date>.rbf`), or `None` when it is not installed under
/// `fat`: the core's own name (its folder and date left out) followed by
/// `-Sinden`, which a reference to the official core never matches. One
/// listing of `_LightGun`, at the launch.
#[must_use]
pub fn sinden_reference(fat: &Path, rbf: &str) -> Option<String> {
    let file = rbf.rsplit('/').next().unwrap_or(rbf);
    // a pinned reference keeps its date: `NES_20240101` is `NES`
    let name = format!("{file}.rbf");
    let base = cores::rbf_base_name(&name);
    if base.is_empty() {
        return None;
    }
    mgl::pinned_rbf_reference(fat, &format!("{SINDEN_CORES_DIR}/{base}-Sinden"))
}

/// [`MisterSpec::plan_on`] with the game's choices: for an MGL plan, the
/// core choice replaces `<rbf>` ([`Mgl::set_core`]); else, when `fat`
/// (the storage root) is given, the core variant chosen (or AUTO's,
/// [`core_variants::choose`]: an explicit one not installed is an error)
/// does, with its set name for a RetroAchievements build and its slots for
/// a compatible core. A slot naming its own core keeps it. With `fat` the
/// reference is pinned to the core's own file so that Main does not pick a
/// longer-named core ([`core_variants::pinned`]), and a slot's or core's
/// `minbuild` refuses an older installed build; a light gun
/// game launched with guns Main knows (`choice.guns`) then takes, with a
/// Sinden, the core's installed Sinden build ([`sinden_reference`]),
/// else, with another gun, the official core, under its own settings name
/// with the game's gun peripheral ([`super::light_gun::prepare_mgl`]),
/// and the options are merged (the game's own options last: they win).
/// A Sinden alone without its build keeps the plain MGL (it cannot aim
/// without the border). Games loaded directly (`.mra`, `.mgl`, `.rbf`,
/// `mode="direct"`) are not changed.
///
/// [`Mgl::set_core`]: super::mgl::Mgl::set_core
pub fn plan_with(
    spec: &MisterSpec,
    rom: &Path,
    style: PathStyle,
    choice: &GameChoice,
    fat: Option<&Path>,
) -> Result<LaunchPlan> {
    // a zipped cartridge: the member, through the zip
    let rom = super::unpack::launch_path(spec, rom)?;
    // a ROM set folder holding its own romset.xml: Main reads that file
    // only through a path relative to the core's home folder (it prefixes
    // the storage root to an absolute one, `neogeo_romset_tx`)
    let style = if spec.lists_romsets()
        && style == PathStyle::Absolute
        && !spec.has_slot_for(&rom.to_string_lossy())
        && super::romsets::has_set_file(&rom)
    {
        PathStyle::HomeRelative
    } else {
        style
    };
    let core = choice.core.trim();
    let batocera_core = !core.is_empty() && core != "auto";
    // the slot naming its own core keeps it whatever the choice (the MSX1
    // tapes and hard disks: the unified MSX core)
    let own_core = spec.slot_has_own_core(&rom);
    let variant = match fat {
        Some(fat) if !batocera_core && !own_core && core_variants::applies_to(spec) => {
            core_variants::choose(
                fat,
                spec,
                &choice.core_variant,
                choice.retroachievements_first,
            )?
        }
        _ => None,
    };
    let compat = variant
        .as_ref()
        .and_then(|v| v.core)
        .and_then(|i| spec.cores.get(i));
    let mut plan = spec.plan_on(&rom, style, compat)?;
    if let LaunchPlan::Mgl(mgl) = &mut plan {
        if batocera_core && !own_core {
            mgl.set_core(core)?;
        }
        match (&variant, fat) {
            (Some(v), _) => {
                log::info!("MiSTer: core {} ({})", v.rbf, v.id);
                if v.kind == core_variants::Kind::RetroAchievements {
                    // the set name `MiSTer.ini`'s [RA_*] section matches, in
                    // the core's own folder (Update_All's RA launchers)
                    let base = spec.rbf.as_deref().unwrap_or(&mgl.rbf);
                    mgl.setname = Some(core_variants::ra_setname(mgl.setname.as_deref(), base));
                    mgl.setname_same_dir = true;
                }
                mgl.rbf.clone_from(&v.rbf);
            }
            // pinned to the core's own file, so that Main does not pick a
            // longer-named core (`N64_80MHz` beside `N64`)
            (None, Some(fat)) => {
                if let Some(reference) = core_variants::pinned(fat, &mgl.rbf) {
                    mgl.rbf = reference;
                }
            }
            (None, None) => {}
        }
        if let Some(fat) = fat
            && let Some(min) = spec.min_build(&rom, compat)
            && let Some(build) = core_variants::installed_build(fat, &mgl.rbf)
            && build < min
        {
            // an older build cannot load these files
            return Err(MisterError::CoreNotFound(format!(
                "{} build {min} or later (build {build} installed)",
                mgl.rbf
            )));
        }
        if !choice.guns.is_empty()
            && let Some(fat) = fat
        {
            prepare_light_gun(mgl, choice, fat);
        }
        mgl.merge_options(choice.options.iter().cloned());
    }
    Ok(plan)
}

/// The light gun part of [`plan_with`]: the core and settings name of a
/// launch with `choice.guns`.
fn prepare_light_gun(mgl: &mut Mgl, choice: &GameChoice, fat: &Path) {
    let sinden = choice.has_sinden();
    let others = choice.guns.iter().any(|g| g.kind != GunKind::Sinden);
    if sinden {
        match sinden_reference(fat, &mgl.rbf) {
            Some(reference) => {
                log::info!("MiSTer: light gun game, Sinden core {reference}");
                mgl.rbf = reference;
                super::light_gun::prepare_mgl(mgl, choice.gun_type, choice.guns.len());
                return;
            }
            None => log::info!("MiSTer: no Sinden build of {} installed", mgl.rbf),
        }
    }
    if others {
        match super::light_gun::prepare_mgl(mgl, choice.gun_type, choice.guns.len()) {
            Some(set) => log::info!("MiSTer: light gun game, {} as {set}", mgl.rbf),
            None => log::info!("MiSTer: {} has no light gun option", mgl.rbf),
        }
    }
}

/// [`Launcher::launch_with`] with the default settings.
pub fn launch_with(spec: &MisterSpec, rom: &Path, choice: &GameChoice) -> Result<LaunchOutcome> {
    Launcher::default().launch_with(spec, rom, choice)
}

/// [`Launcher::prepare_startup`] with the default settings.
pub fn prepare_startup(
    spec: &MisterSpec,
    rom: &Path,
    choice: &GameChoice,
    file: &Path,
) -> Result<PathBuf> {
    Launcher::default().prepare_startup(spec, rom, choice, file)
}

/// Runs the startup game at boot, before MiSTerStation takes the
/// screen: `load_core` of `target`, then a wait until the user is back on
/// the menu core. Main_MiSTer's own `bootcore=` does the same for a core
/// alone; both may be set, Main's runs first.
pub fn launch_startup_game(target: &Path) -> Result<()> {
    let launcher = Launcher::default();
    let LaunchOutcome::Started { core, .. } = launcher.launch_target(target)?;
    log::info!("MiSTer: startup game running on core \"{core}\"");
    launcher.wait_until_menu(None).map(|_| ())
}

/// [`Launcher::wait_until_menu`] with the default settings, no timeout.
pub fn wait_until_menu() -> Result<WaitResult> {
    Launcher::default().wait_until_menu(None)
}

/// [`Launcher::wait_until_menu_and_clean`] with the default settings, no
/// timeout: after a game's launch, the wait for the menu core, then the
/// removal of the game's MGL.
pub fn wait_until_menu_after(outcome: &LaunchOutcome) -> Result<WaitResult> {
    Launcher::default().wait_until_menu_and_clean(outcome, None)
}

// ---------------------------------------------------------------------------
// Save states: loading a slot at launch (Batocera's save-state picker)
//
// MGL cannot ask a core to load a save state. Main_MiSTer maps the game's
// `savestates/<core>/<rom>_<n>.ss` files into the core's memory when the
// game loads (`process_ss`); the cores that support save states then load
// slot n on a keyboard shortcut (F1 to F4 on the console cores, Alt+F1 to
// F4 saving). So once the core runs, MiSTerStation types the shortcut on
// a virtual keyboard of its own.
//
// TO VERIFY ON THE DEVICE, core by core: the shortcut, the delay after the
// core start (the MGL's own delay, then the game's loading), and that Main
// forwards the key to the core while its OSD is closed. Cores missing from
// [`STATE_LOAD_KEYS`] start the game without loading the state.

/// Linux key codes (`linux/input-event-codes.h`) of the shortcuts.
pub mod state_keys {
    pub const F1: u16 = 59;
    pub const F2: u16 = 60;
    pub const F3: u16 = 61;
    pub const F4: u16 = 62;
}

/// How a core loads its save-state slots from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateLoadKeys {
    /// The core name, as Main writes it to `/tmp/CORENAME` (compared
    /// without case).
    pub core: &'static str,
    /// The key loading slot 1 to 4.
    pub keys: [u16; 4],
    /// How long after the core start the key is sent: the MGL delay, the
    /// game's loading and the core's reset.
    pub after_start: Duration,
}

/// The load-state shortcut of the console cores (F1 to F4, the
/// convention of the MiSTer cores with save states). To verify on the
/// device, core by core.
const F_KEYS: [u16; 4] = [
    state_keys::F1,
    state_keys::F2,
    state_keys::F3,
    state_keys::F4,
];

/// The cores whose save states can be loaded at launch (to verify on the
/// device).
pub const STATE_LOAD_KEYS: &[StateLoadKeys] = &[
    StateLoadKeys {
        core: "NES",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "SNES",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "SMS",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "MegaDrive",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "Genesis",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "TGFX16",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "GAMEBOY",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "GBA",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "MegaCD",
        keys: F_KEYS,
        after_start: Duration::from_secs(10),
    },
    StateLoadKeys {
        core: "S32X",
        keys: F_KEYS,
        after_start: Duration::from_secs(4),
    },
    StateLoadKeys {
        core: "PSX",
        keys: F_KEYS,
        after_start: Duration::from_secs(10),
    },
    StateLoadKeys {
        core: "N64",
        keys: F_KEYS,
        after_start: Duration::from_secs(6),
    },
    StateLoadKeys {
        core: "Saturn",
        keys: F_KEYS,
        after_start: Duration::from_secs(10),
    },
];

/// The load-state shortcut of `core`, when known. A light gun settings
/// name (`PSX-Sinden`, `PSX-Gun`, which Main writes to `/tmp/CORENAME`)
/// is its core's.
pub fn state_load_keys(core: &str) -> Option<&'static StateLoadKeys> {
    let core = super::light_gun::core_of(core.trim());
    STATE_LOAD_KEYS
        .iter()
        .find(|k| k.core.eq_ignore_ascii_case(core))
}

/// A save state to load once the game's core runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateLoad {
    /// The game it was chosen for.
    pub rom: PathBuf,
    /// Main's slot (1 to 4).
    pub slot: u32,
}

thread_local! {
    /// The state chosen for the next launch.
    static PENDING_STATE_LOAD: std::cell::RefCell<Option<StateLoad>> =
        const { std::cell::RefCell::new(None) };
}

/// Sets (or clears) the save state the next launch of `load.rom` loads.
pub fn set_pending_state_load(load: Option<StateLoad>) {
    PENDING_STATE_LOAD.with(|p| *p.borrow_mut() = load);
}

/// The save state chosen for `rom`; any other pending one is dropped (its
/// launch did not happen).
fn take_state_load(rom: &Path) -> Option<StateLoad> {
    PENDING_STATE_LOAD
        .with(|p| p.borrow_mut().take())
        .filter(|l| l.rom == rom)
}

/// Types the load-state shortcut of `slot` on a virtual keyboard once
/// `core` had the time to load its game. Main opens the new device when
/// it appears (it watches `/dev/input`); the keyboard is destroyed after
/// the key. Nothing is done for a core without a known shortcut.
fn send_state_load(core: &str, slot: u32) -> Result<()> {
    let Some(keys) = state_load_keys(core) else {
        log::warn!("MiSTer: no load-state shortcut known for core \"{core}\"");
        return Ok(());
    };
    let Some(&key) = usize::try_from(slot)
        .ok()
        .and_then(|s| s.checked_sub(1))
        .and_then(|i| keys.keys.get(i))
    else {
        return Ok(());
    };
    let start = Instant::now();
    let kbd = super::framebuffer::VirtualKeyboard::create("MiSTerStation save states")?;
    // Main opens the new keyboard after its device scan
    while !kbd.opened_by_main() && start.elapsed() < keys.after_start {
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(rest) = keys.after_start.checked_sub(start.elapsed()) {
        std::thread::sleep(rest);
    }
    log::info!("MiSTer: loading save state {slot} of core \"{core}\"");
    kbd.tap(key, Duration::from_millis(150))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::thread;

    #[test]
    fn mgl_names() {
        assert_eq!(
            mgl_file_name(Path::new("/g/Super Mario (USA).nes")),
            "Super Mario (USA).mgl"
        );
        assert_eq!(mgl_file_name(Path::new("/g/.nes")), "nes.mgl");
        assert_eq!(mgl_file_name(Path::new("/")), "game.mgl");
        assert_eq!(mgl_file_name(Path::new("/g/a\nb.nes")), "a_b.mgl");
        assert!(mgl_file_name(Path::new(&format!("/g/{}.nes", "é".repeat(200)))).len() <= 124);
    }

    #[test]
    fn watcher_sees_main_style_rewrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CORENAME");
        crate::test_support::write_by_child(&path, "NES", 0o644);
        let w = CoreNameWatcher::new(&path).unwrap();
        assert_eq!(w.current().as_deref(), Some("NES"));
        assert_eq!(
            w.wait_until(Some(Duration::from_millis(50)), |c| c == "MENU")
                .unwrap(),
            WaitResult::Timeout
        );
        let p = path.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            fs::write(dir_sibling(&p, "OTHER"), "x").unwrap(); // other file: ignored
            crate::test_support::write_by_child(&p, "SNES", 0o644); // other core: keep waiting
            thread::sleep(Duration::from_millis(50));
            crate::test_support::write_by_child(&p, "MENU", 0o644);
        });
        assert_eq!(
            w.wait_until(Some(crate::test_support::WAIT), |c| c == "MENU")
                .unwrap(),
            WaitResult::Ready("MENU".into())
        );
        writer.join().unwrap();
        // Already true: returns at once.
        assert_eq!(
            w.wait_until(Some(Duration::from_millis(1)), |c| c == "MENU")
                .unwrap(),
            WaitResult::Ready("MENU".into())
        );
    }

    fn dir_sibling(p: &Path, name: &str) -> PathBuf {
        p.parent().unwrap().join(name)
    }

    #[test]
    fn watcher_wait_write_needs_a_new_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CORENAME");
        crate::test_support::write_by_child(&path, "MENU", 0o644);
        let w = CoreNameWatcher::new(&path).unwrap();
        assert_eq!(
            w.wait_write(Some(Duration::from_millis(30))).unwrap(),
            WaitResult::Timeout
        );
        crate::test_support::write_by_child(&path, "PSX", 0o644);
        assert_eq!(
            w.wait_write(Some(crate::test_support::WAIT)).unwrap(),
            WaitResult::Ready("PSX".into())
        );
    }

    fn spec(xml: &str) -> MisterSpec {
        let mut doc = crate::core::utils::pugixml::XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        MisterSpec::from_system_node(doc.document_element().unwrap())
            .unwrap()
            .unwrap()
    }

    fn test_launcher(root: &Path) -> Launcher {
        let fifo = root.join("MiSTer_cmd");
        rustix::fs::mkfifoat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::Mode::from_raw_mode(0o666),
        )
        .unwrap();
        Launcher {
            cfg: LauncherConfig {
                mgl_dir: root.join("mgl"),
                path_style: PathStyle::Absolute,
                storage: Storage {
                    fat: root.join("fat"),
                },
                corename: root.join("CORENAME"),
                check_installed: true,
                start_timeout: crate::test_support::WAIT,
            },
            writer: CommandWriter::new(fifo),
        }
    }

    #[test]
    fn prepare_writes_the_mgl_and_checks_the_core() {
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        let s = spec(
            r#"<system><name>nes</name><mister rbf="_Console/NES" type="f" index="0" delay="2"/></system>"#,
        );
        let rom = Path::new("/media/fat/games/NES/Game.nes");
        assert!(matches!(
            l.prepare(&s, rom),
            Err(MisterError::CoreNotFound(_))
        ));
        fs::create_dir_all(t.path().join("fat/_Console")).unwrap();
        fs::write(t.path().join("fat/_Console/NES_20240101.rbf"), b"").unwrap();
        fs::create_dir_all(&l.cfg.mgl_dir).unwrap();
        fs::write(l.cfg.mgl_dir.join("Old.mgl"), b"").unwrap();
        let mgl = l.prepare(&s, rom).unwrap();
        assert_eq!(mgl, l.cfg.mgl_dir.join("Game.mgl"));
        assert_eq!(
            fs::read_to_string(&mgl).unwrap(),
            "<mistergamedescription>\n\
             \t<rbf>_Console/NES</rbf>\n\
             \t<file delay=\"2\" type=\"f\" index=\"0\" path=\"/media/fat/games/NES/Game.nes\"/>\n\
             </mistergamedescription>\n"
        );
        assert!(!l.cfg.mgl_dir.join("Old.mgl").exists());
        // written atomically: only the MGL is left
        assert_eq!(fs::read_dir(&l.cfg.mgl_dir).unwrap().count(), 1);

        let arcade = spec(r#"<system><name>arcade</name><mister mode="direct"/></system>"#);
        let mra = t.path().join("fat/_Arcade/Pac.mra");
        fs::create_dir_all(mra.parent().unwrap()).unwrap();
        fs::write(
            &mra,
            "<misterromdescription><rbf>pacman</rbf></misterromdescription>",
        )
        .unwrap();
        assert!(matches!(
            l.prepare(&arcade, &mra),
            Err(MisterError::CoreNotFound(_))
        ));
        fs::create_dir_all(t.path().join("fat/_Arcade/cores")).unwrap();
        fs::write(
            t.path().join("fat/_Arcade/cores/Arcade-Pacman_2024.rbf"),
            b"",
        )
        .unwrap();
        assert_eq!(l.prepare(&arcade, &mra).unwrap(), mra);
    }

    #[test]
    fn game_choices_go_into_the_mgl() {
        let s = spec(
            r#"<system><name>snes</name><mister rbf="_Console/SNES" type="f" index="0"/></system>"#,
        );
        let rom = Path::new("/media/fat/games/SNES/Zelda.sfc");
        let choice = |core: &str| GameChoice {
            core: core.to_owned(),
            options: vec![MglOption {
                name: "Aspect ratio".into(),
                value: "1".into(),
                page: None,
                default: false,
            }],
            ..GameChoice::default()
        };
        let mgl = |choice: &GameChoice, fat: Option<&Path>| match plan_with(
            &s,
            rom,
            PathStyle::Absolute,
            choice,
            fat,
        )
        .unwrap()
        {
            LaunchPlan::Mgl(mgl) => mgl,
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        };
        assert_eq!(mgl(&GameChoice::default(), None).rbf, "_Console/SNES");
        let m = mgl(&choice("SNES_dev"), None);
        assert_eq!(m.rbf, "_Console/SNES_dev");
        assert_eq!(m.options.len(), 1);
        assert_eq!(mgl(&choice("auto"), None).rbf, "_Console/SNES");
        assert_eq!(mgl(&choice("_Other/X"), None).rbf, "_Other/X");

        // pinned to the chosen core's file
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("_Console")).unwrap();
        fs::write(t.path().join("_Console/SNES_20240101.rbf"), b"").unwrap();
        fs::write(t.path().join("_Console/SNES_dev_20240202.rbf"), b"").unwrap();
        assert_eq!(
            mgl(&choice("SNES"), Some(t.path())).rbf,
            "_Console/SNES_20240101"
        );

        // arcade sets load as they are
        let mra = Path::new("/media/fat/_Arcade/Pac.mra");
        assert_eq!(
            plan_with(
                &s,
                mra,
                PathStyle::Absolute,
                &GameChoice {
                    guns: vec![main_gun(GunKind::Sinden, SINDEN_IDS)],
                    ..choice("X")
                },
                Some(t.path())
            )
            .unwrap(),
            LaunchPlan::Direct(mra.to_path_buf())
        );
        assert_eq!(
            plan_with(&s, mra, PathStyle::Absolute, &choice("X"), None).unwrap(),
            LaunchPlan::Direct(mra.to_path_buf())
        );
    }

    #[test]
    fn core_variants_go_into_the_mgl() {
        let s = spec(
            r#"<system><name>nes</name><mister rbf="_Console/NES" folder="NES">
                <slot ext=".nes" type="f" index="1" delay="2"/>
                <slot ext=".fds" type="f" index="1" delay="2" setname="FDS"/>
               </mister></system>"#,
        );
        let t = tempfile::tempdir().unwrap();
        let fat = t.path();
        for f in [
            "_Console/NES_20260823.rbf",
            "_Console/NESX_20260823.rbf",
            "_RA_Cores/Cores/NES.rbf",
            "_Unstable/NES_unstable_20261116_1071c5.rbf",
        ] {
            fs::create_dir_all(fat.join(f).parent().unwrap()).unwrap();
            fs::write(fat.join(f), b"").unwrap();
        }
        let plan = |game: &str, variant: &str, ra_first: bool| {
            plan_with(
                &s,
                &Path::new("/media/fat/games/NES").join(game),
                PathStyle::Absolute,
                &GameChoice {
                    core_variant: variant.to_owned(),
                    retroachievements_first: ra_first,
                    ..GameChoice::default()
                },
                Some(fat),
            )
        };
        let mgl = |game: &str, variant: &str, ra_first: bool| match plan(game, variant, ra_first)
            .unwrap()
        {
            LaunchPlan::Mgl(mgl) => mgl,
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        };
        let m = mgl("Zelda.nes", "", false);
        assert_eq!(
            (m.rbf.as_str(), m.setname.as_deref()),
            ("_Console/NES", None)
        );
        // RetroAchievements: the set name [RA_*] matches, the core's folder
        let m = mgl("Zelda.nes", "", true);
        assert_eq!(m.rbf, "_RA_Cores/Cores/NES");
        assert_eq!(m.setname.as_deref(), Some("RA_NES"));
        assert!(m.setname_same_dir);
        assert!(
            m.to_xml()
                .unwrap()
                .contains("<setname same_dir=\"1\">RA_NES</setname>")
        );
        let m = mgl("Metroid.fds", core_variants::RETROACHIEVEMENTS, false);
        assert_eq!(m.setname.as_deref(), Some("RA_FDS"));
        assert_eq!(
            mgl("Zelda.nes", core_variants::UNSTABLE, false).rbf,
            "_Unstable/NES_unstable"
        );
        // an explicit build not installed: an error, no other core
        assert!(matches!(
            plan("Zelda.nes", core_variants::YC, false),
            Err(MisterError::CoreNotFound(_))
        ));
        // without the storage (Main's favorites): the system's core
        let m = match plan_with(
            &s,
            Path::new("/media/fat/games/NES/Zelda.nes"),
            PathStyle::Absolute,
            &GameChoice {
                core_variant: core_variants::YC.to_owned(),
                ..GameChoice::default()
            },
            None,
        )
        .unwrap()
        {
            LaunchPlan::Mgl(mgl) => mgl,
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        };
        assert_eq!(m.rbf, "_Console/NES");
    }

    /// The MSX1 games (Degauss's rules): tapes and hard disks always on the
    /// unified MSX core, built 20261118 or later; the unified core offered
    /// for the other files with its own slots, not in an older build.
    #[test]
    fn msx1_tapes_and_hard_disks_use_the_unified_msx_core() {
        let s = shipped_spec("msx");
        let t = tempfile::tempdir().unwrap();
        let fat = t.path();
        let add = |f: &str| {
            fs::create_dir_all(fat.join(f).parent().unwrap()).unwrap();
            fs::write(fat.join(f), b"").unwrap();
        };
        let plan = |game: &str, variant: &str| {
            plan_with(
                &s,
                &Path::new("/media/fat/games/MSX1").join(game),
                PathStyle::Absolute,
                &GameChoice {
                    core_variant: variant.to_owned(),
                    ..GameChoice::default()
                },
                Some(fat),
            )
        };
        let file = |game: &str, variant: &str| match plan(game, variant).unwrap() {
            LaunchPlan::Mgl(mgl) => {
                let xml = mgl.to_xml().unwrap();
                let item = xml.lines().find(|l| l.contains("<file")).unwrap().trim();
                let index = item.split("index=\"").nth(1).unwrap();
                let ty = item.split("type=\"").nth(1).unwrap();
                format!("{} {}{}", mgl.rbf, &ty[..1], &index[..1])
            }
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        };
        // the 1chipMSX core (the unified core's name, older): refused
        add("_Computer/MSX_20250101.rbf");
        add("_Computer/MSX1_20250101.rbf");
        assert!(matches!(
            plan("Game.cas", ""),
            Err(MisterError::CoreNotFound(_))
        ));
        assert_eq!(file("Game.rom", ""), "_Computer/MSX1 f2");
        assert!(plan("Game.rom", "_Computer/MSX").is_err());

        add("_Computer/MSX_20261212.rbf");
        assert_eq!(file("Game.cas", ""), "_Computer/MSX f5");
        assert_eq!(file("Game.vhd", ""), "_Computer/MSX s0");
        // the unified core chosen: its own slots
        assert_eq!(file("Game.rom", "_Computer/MSX"), "_Computer/MSX f3");
        assert_eq!(file("Game.dsk", "_Computer/MSX"), "_Computer/MSX s1");
        // another MSX1 build chosen: tapes and hard disks unchanged
        add("_Unstable/MSX1_unstable_20261201_abcdef.rbf");
        assert_eq!(file("Game.rom", "unstable"), "_Unstable/MSX1_unstable f2");
        assert_eq!(file("Game.cas", "unstable"), "_Computer/MSX f5");
    }

    /// A gun Main_MiSTer knows, as `gun_manager::main_guns` gives it.
    fn main_gun(kind: GunKind, ids: (u16, u16)) -> MainGun {
        use crate::core::input_manager::light_guns::MainQuirk;
        let quirk = match kind {
            GunKind::GunCon2 => MainQuirk::LightgunCrt,
            GunKind::XGunner | GunKind::RetroShooter => MainQuirk::LightgunMouse,
            _ => MainQuirk::Lightgun,
        };
        MainGun { kind, quirk, ids }
    }

    const SINDEN_IDS: (u16, u16) = (0x16c0, 0x0f39);
    const GUNCON2_IDS: (u16, u16) = (0x0b9a, 0x016a);

    #[test]
    fn a_sinden_launches_the_installed_sinden_build() {
        let s = spec(
            r#"<system><name>nes</name><mister rbf="_Console/NES" type="f" index="1"/></system>"#,
        );
        let rom = Path::new("/media/fat/games/NES/Duck Hunt.nes");
        let t = tempfile::tempdir().unwrap();
        let fat = t.path();
        fs::create_dir_all(fat.join("_Console")).unwrap();
        fs::write(fat.join("_Console/NES_20240101.rbf"), b"").unwrap();
        let rbf =
            |choice: &GameChoice| match plan_with(&s, rom, PathStyle::Absolute, choice, Some(fat))
                .unwrap()
            {
                LaunchPlan::Mgl(mgl) => mgl.rbf,
                LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
            };
        let sinden = GameChoice {
            guns: vec![main_gun(GunKind::Sinden, SINDEN_IDS)],
            ..GameChoice::default()
        };
        // not installed: the official core
        assert_eq!(rbf(&sinden), "_Console/NES");
        fs::create_dir_all(fat.join("_LightGun")).unwrap();
        assert_eq!(rbf(&sinden), "_Console/NES");
        // installed: the newest build, through Main's own lookup
        fs::write(fat.join("_LightGun/NES-Sinden_20261120.rbf"), b"").unwrap();
        fs::write(fat.join("_LightGun/NES-Sinden_20261121.rbf"), b"").unwrap();
        fs::write(fat.join("_LightGun/SNES-Sinden_20261121.rbf"), b"").unwrap();
        assert_eq!(rbf(&sinden), "_LightGun/NES-Sinden");
        assert_eq!(
            cores::resolve_rbf_in(fat, "_LightGun/NES-Sinden").unwrap(),
            fat.join("_LightGun/NES-Sinden_20261121.rbf")
        );
        // no Sinden plugged, or not a light gun game: unchanged
        assert_eq!(rbf(&GameChoice::default()), "_Console/NES");
        // another gun: the official core, never the Sinden build
        let guncon = GameChoice {
            guns: vec![main_gun(GunKind::GunCon2, GUNCON2_IDS)],
            ..GameChoice::default()
        };
        assert_eq!(rbf(&guncon), "_Console/NES");
        // a Sinden and another gun: the Sinden build (its border), which
        // the other gun uses too
        let mixed = GameChoice {
            guns: vec![
                main_gun(GunKind::GunCon2, GUNCON2_IDS),
                main_gun(GunKind::Sinden, SINDEN_IDS),
            ],
            ..GameChoice::default()
        };
        assert!(mixed.has_sinden() && !guncon.has_sinden());
        assert_eq!(rbf(&mixed), "_LightGun/NES-Sinden");
        // the game's own core choice: its Sinden build, if any
        let chosen = |core: &str| GameChoice {
            core: core.to_owned(),
            ..sinden.clone()
        };
        assert_eq!(rbf(&chosen("NES")), "_LightGun/NES-Sinden");
        assert_eq!(rbf(&chosen("NES_YC")), "_Console/NES_YC");
        // a reference with its date, or another folder
        assert_eq!(
            sinden_reference(fat, "_Console/NES_20240101").as_deref(),
            Some("_LightGun/NES-Sinden")
        );
        assert_eq!(
            sinden_reference(fat, "SNES").as_deref(),
            Some("_LightGun/SNES-Sinden")
        );
        assert_eq!(sinden_reference(fat, "_Console/PSX"), None);
        // no storage root (save states' core name): unchanged
        match plan_with(&s, rom, PathStyle::Absolute, &sinden, None).unwrap() {
            LaunchPlan::Mgl(mgl) => assert_eq!(mgl.rbf, "_Console/NES"),
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        }
    }

    /// A menu map with its OSD combo (entries 21 and 22) set: what a light
    /// gun launch leaves, the combo being filled once the map is written.
    fn with_osd(mut map: Vec<u8>, first: u32, second: u32) -> Vec<u8> {
        map[84..88].copy_from_slice(&first.to_le_bytes());
        map[88..92].copy_from_slice(&second.to_le_bytes());
        map
    }

    #[test]
    fn a_sinden_launch_sets_up_the_gun_for_the_core() {
        use super::super::light_gun::{self, SINDEN};
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        let fat = l.cfg.storage.fat.clone();
        let s = spec(
            r#"<system><name>psx</name><mister rbf="_Console/PSX" type="s" index="1" delay="1"/></system>"#,
        );
        let rom = Path::new("/media/fat/games/PSX/Lethal Enforcers.chd");
        fs::create_dir_all(fat.join("_Console")).unwrap();
        fs::write(fat.join("_Console/PSX_20240101.rbf"), b"").unwrap();
        fs::create_dir_all(fat.join("_LightGun")).unwrap();
        fs::write(fat.join("_LightGun/PSX-Sinden_20261121.rbf"), b"").unwrap();
        let config = fat.join("config");

        // no gun plugged: the official core, nothing written
        let plain = l.prepare_with(&s, rom, &GameChoice::default()).unwrap();
        let xml = fs::read_to_string(&plain).unwrap();
        assert!(xml.contains("<rbf>_Console/PSX</rbf>") && !xml.contains("setname"));
        assert!(!config.exists());

        // a Sinden: its build, its own settings, the gun's maps; the
        // game's own option wins over the peripheral
        let choice = GameChoice {
            guns: vec![main_gun(GunKind::Sinden, SINDEN_IDS)],
            gun_type: Some("justifier"),
            options: vec![MglOption {
                name: "Pad2".into(),
                value: "Off".into(),
                page: None,
                default: false,
            }],
            ..GameChoice::default()
        };
        let mgl = l.prepare_with(&s, rom, &choice).unwrap();
        assert_eq!(
            fs::read_to_string(&mgl).unwrap(),
            "<mistergamedescription>\n\
             \t<rbf>_LightGun/PSX-Sinden</rbf>\n\
             \t<setname same_dir=\"1\">PSX-Sinden</setname>\n\
             \t<file delay=\"1\" type=\"s\" index=\"1\" path=\"/media/fat/games/PSX/Lethal Enforcers.chd\"/>\n\
             \t<option name=\"Pad1\" value=\"Justifier\"/>\n\
             \t<option name=\"Pad2\" value=\"Off\"/>\n\
             </mistergamedescription>\n"
        );
        let psx = light_gun::find("PSX").unwrap();
        assert_eq!(
            fs::read(config.join("inputs/input_16c0_0f39_v3.map")).unwrap(),
            with_osd(light_gun::menu_map(&SINDEN), 0x125, 0x123)
        );
        assert_eq!(
            fs::read(config.join("inputs/PSX-Sinden_input_16c0_0f39_v3.map")).unwrap(),
            light_gun::core_map(psx, &SINDEN)
        );
        assert_eq!(
            fs::read(config.join("PSX-Sinden.CFG")).unwrap(),
            light_gun::status_bytes(psx)
        );
        // the official core's files are not touched
        assert!(!config.join("PSX.CFG").exists());

        // Main names the core by its setname: its save-state keys are PSX's
        assert_eq!(state_load_keys("PSX-Sinden"), state_load_keys("PSX"));
        assert!(state_load_keys("PSX-Sinden").is_some());
    }

    #[test]
    fn the_second_port_is_a_gun_only_with_two_guns() {
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        let fat = l.cfg.storage.fat.clone();
        let s = spec(
            r#"<system><name>psx</name><mister rbf="_Console/PSX" type="s" index="1" delay="1"/></system>"#,
        );
        let rom = Path::new("/media/fat/games/PSX/Time Crisis.chd");
        fs::create_dir_all(fat.join("_LightGun")).unwrap();
        fs::write(fat.join("_LightGun/PSX-Sinden_20261121.rbf"), b"").unwrap();
        // two guns of one model are two guns, with one map
        for (guns, pad2) in [(1, "Dualshock"), (2, "GunCon")] {
            let choice = GameChoice {
                guns: vec![main_gun(GunKind::Sinden, SINDEN_IDS); guns],
                ..GameChoice::default()
            };
            let mgl = l.prepare_with(&s, rom, &choice).unwrap();
            let xml = fs::read_to_string(&mgl).unwrap();
            assert!(xml.contains("<option name=\"Pad1\" value=\"GunCon\"/>"));
            assert!(xml.contains(&format!("<option name=\"Pad2\" value=\"{pad2}\"/>")));
        }
        assert_eq!(fs::read_dir(fat.join("config/inputs")).unwrap().count(), 2);
    }

    #[test]
    fn another_gun_sets_up_the_official_core_under_its_own_name() {
        use super::super::light_gun::{self, GUNCON2};
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        let fat = l.cfg.storage.fat.clone();
        let s = spec(
            r#"<system><name>psx</name><mister rbf="_Console/PSX" type="s" index="1" delay="1"/></system>"#,
        );
        let rom = Path::new("/media/fat/games/PSX/Time Crisis.chd");
        fs::create_dir_all(fat.join("_Console")).unwrap();
        fs::write(fat.join("_Console/PSX_20240101.rbf"), b"").unwrap();
        let config = fat.join("config");

        // a GunCon 2 and a GUN4IR (codes unknown: no map, the options
        // still); the Sinden build is not looked for
        let gun4ir = (0x2341, 0x8042);
        let choice = GameChoice {
            guns: vec![
                main_gun(GunKind::GunCon2, GUNCON2_IDS),
                main_gun(GunKind::Gun4Ir, gun4ir),
            ],
            ..GameChoice::default()
        };
        let mgl = l.prepare_with(&s, rom, &choice).unwrap();
        assert_eq!(
            fs::read_to_string(&mgl).unwrap(),
            "<mistergamedescription>\n\
             \t<rbf>_Console/PSX</rbf>\n\
             \t<setname same_dir=\"1\">PSX-Gun</setname>\n\
             \t<file delay=\"1\" type=\"s\" index=\"1\" path=\"/media/fat/games/PSX/Time Crisis.chd\"/>\n\
             \t<option name=\"Pad1\" value=\"GunCon\"/>\n\
             \t<option name=\"Pad2\" value=\"GunCon\"/>\n\
             </mistergamedescription>\n"
        );
        let psx = light_gun::find("PSX").unwrap();
        assert_eq!(
            fs::read(config.join("inputs/input_0b9a_016a_v3.map")).unwrap(),
            with_osd(light_gun::menu_map(&GUNCON2), 0x13a, 0x13b)
        );
        assert_eq!(
            fs::read(config.join("inputs/PSX-Gun_input_0b9a_016a_v3.map")).unwrap(),
            light_gun::core_map(psx, &GUNCON2)
        );
        assert_eq!(
            fs::read(config.join("PSX-Gun.CFG")).unwrap(),
            light_gun::status_bytes(psx)
        );
        assert!(!config.join("inputs/input_2341_8042_v3.map").exists());
        assert!(
            !config
                .join("inputs/PSX-Gun_input_2341_8042_v3.map")
                .exists()
        );
        assert!(!config.join("PSX.CFG").exists());
        assert_eq!(state_load_keys("PSX-Gun"), state_load_keys("PSX"));

        // a core without a gun option: unchanged, nothing written
        let gb = spec(
            r#"<system><name>gb</name><mister rbf="_Console/Gameboy" type="f" index="1"/></system>"#,
        );
        fs::write(fat.join("_Console/Gameboy_20240101.rbf"), b"").unwrap();
        let mgl = l
            .prepare_with(&gb, Path::new("/media/fat/games/GAMEBOY/a.gb"), &choice)
            .unwrap();
        assert!(!fs::read_to_string(&mgl).unwrap().contains("setname"));
        assert!(!config.join("Gameboy-Gun.CFG").exists());
    }

    #[test]
    fn startup_mgl_is_written_aside() {
        let t = tempfile::tempdir().unwrap();
        let mut l = test_launcher(t.path());
        l.cfg.check_installed = false;
        fs::create_dir_all(&l.cfg.mgl_dir).unwrap();
        fs::write(l.cfg.mgl_dir.join("Old.mgl"), b"").unwrap();
        let s = spec(
            r#"<system><name>nes</name><mister rbf="_Console/NES" type="f" index="1" delay="2"/></system>"#,
        );
        let file = t.path().join("home/bootgame.mgl");
        let rom = Path::new("/media/fat/games/NES/Game.nes");
        let choice = GameChoice {
            core: "NES_alt".into(),
            ..GameChoice::default()
        };
        assert_eq!(l.prepare_startup(&s, rom, &choice, &file).unwrap(), file);
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("<rbf>_Console/NES_alt</rbf>")
        );
        // the launch folder is left alone
        assert!(l.cfg.mgl_dir.join("Old.mgl").exists());
    }

    /// Simulates Main: reads the FIFO, then "restarts" by rewriting CORENAME.
    #[test]
    fn launch_then_wait_until_menu() {
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        fs::create_dir_all(t.path().join("fat/_Console")).unwrap();
        fs::write(t.path().join("fat/_Console/SNES_20240101.rbf"), b"").unwrap();
        let corename = l.cfg.corename.clone();
        crate::test_support::write_by_child(&corename, "MENU", 0o644);
        let fifo = l.writer.path().to_path_buf();
        let reader = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo)
            .unwrap();
        let main = thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 1024];
            let n = reader.read(&mut buf).unwrap();
            let cmd = String::from_utf8(buf[..n].to_vec()).unwrap();
            thread::sleep(Duration::from_millis(50));
            crate::test_support::write_by_child(&corename, "SNES", 0o644);
            thread::sleep(Duration::from_millis(100));
            crate::test_support::write_by_child(&corename, "MENU", 0o644);
            cmd
        });
        let s = spec(
            r#"<system><name>snes</name><mister rbf="_Console/SNES" type="f" index="0" delay="2"/></system>"#,
        );
        let out = l
            .launch(&s, Path::new("/media/fat/games/SNES/Zelda.sfc"))
            .unwrap();
        let mgl = l.cfg.mgl_dir.join("Zelda.mgl");
        assert_eq!(
            out,
            LaunchOutcome::Started {
                core: "SNES".into(),
                loaded: mgl.clone()
            }
        );
        // Main may read it again while the core runs (switching INI)
        assert!(mgl.exists());
        assert_eq!(
            l.wait_until_menu_and_clean(&out, Some(crate::test_support::WAIT))
                .unwrap(),
            WaitResult::Ready("MENU".into())
        );
        assert_eq!(
            main.join().unwrap(),
            format!("load_core {}\n", mgl.display())
        );
        // the menu core is back: the MGL is gone
        assert!(!mgl.exists());
    }

    /// Main's Cores menu's choices (`browse="main"` systems: the cores,
    /// Main's favorites, the MGL collections) go to `load_core` as they
    /// are, as Main's menu loads them: a `.rbf` and a favorite's `.mgl`
    /// (whose core is checked first, as an `.mra`'s), never rewritten nor
    /// removed after the game.
    #[test]
    fn main_browser_files_are_loaded_as_they_are() {
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        let cores = spec(
            r#"<system><name>mistercores</name><mister mode="direct" browse="main"/></system>"#,
        );
        assert!(cores.browse.is_some());
        let fat = t.path().join("fat");
        let rbf = fat.join("_Computer/AtariST_20240101.rbf");
        let favorite = fat.join("_@Favorites/_RPG/Zelda.mgl");
        fs::create_dir_all(rbf.parent().unwrap()).unwrap();
        fs::create_dir_all(favorite.parent().unwrap()).unwrap();
        fs::write(&rbf, b"").unwrap();
        let favorite_xml = "<mistergamedescription>\n\t<rbf>_Console/SNES</rbf>\n\t\
             <file delay=\"1\" type=\"f\" index=\"0\" path=\"../games/SNES/Zelda.sfc\"/>\n\
             </mistergamedescription>\n";
        fs::write(&favorite, favorite_xml).unwrap();
        assert_eq!(l.prepare(&cores, &rbf).unwrap(), rbf);
        // the favorite's core is not installed: refused before `load_core`
        assert!(matches!(
            l.prepare(&cores, &favorite),
            Err(MisterError::CoreNotFound(_))
        ));
        fs::create_dir_all(fat.join("_Console")).unwrap();
        fs::write(fat.join("_Console/SNES_20240101.rbf"), b"").unwrap();
        assert_eq!(l.prepare(&cores, &favorite).unwrap(), favorite);
        // nothing written to the MGL folder, the favorite unchanged
        assert!(!l.cfg.mgl_dir.exists());
        assert_eq!(fs::read_to_string(&favorite).unwrap(), favorite_xml);

        // launched: `load_core <the favorite>`, kept once the menu is back
        let corename = l.cfg.corename.clone();
        crate::test_support::write_by_child(&corename, "MENU", 0o644);
        let reader = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(l.writer.path())
            .unwrap();
        let main = thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 1024];
            let n = reader.read(&mut buf).unwrap();
            let cmd = String::from_utf8(buf[..n].to_vec()).unwrap();
            thread::sleep(Duration::from_millis(50));
            crate::test_support::write_by_child(&corename, "SNES", 0o644);
            cmd
        });
        let out = l.launch(&cores, &favorite).unwrap();
        assert_eq!(
            main.join().unwrap(),
            format!("load_core {}\n", favorite.display())
        );
        crate::test_support::write_by_child(&l.cfg.corename, "MENU", 0o644);
        l.wait_until_menu_and_clean(&out, Some(crate::test_support::WAIT))
            .unwrap();
        assert_eq!(fs::read_to_string(&favorite).unwrap(), favorite_xml);
    }

    /// The MGL stays while the menu core is not back, and only the
    /// launcher's own MGLs are removed.
    #[test]
    fn only_a_consumed_launch_mgl_is_removed() {
        let t = tempfile::tempdir().unwrap();
        let l = test_launcher(t.path());
        fs::create_dir_all(&l.cfg.mgl_dir).unwrap();
        let mgl = l.cfg.mgl_dir.join("Zelda.mgl");
        fs::write(&mgl, "<mistergamedescription/>").unwrap();
        let started = |loaded: &Path| LaunchOutcome::Started {
            core: "SNES".into(),
            loaded: loaded.to_path_buf(),
        };
        // the core still runs: kept
        crate::test_support::write_by_child(&l.cfg.corename, "SNES", 0o644);
        assert_eq!(
            l.wait_until_menu_and_clean(&started(&mgl), Some(Duration::from_millis(20)))
                .unwrap(),
            WaitResult::Timeout
        );
        assert!(mgl.exists());
        // the menu is back, but the target is not the launcher's MGL
        crate::test_support::write_by_child(&l.cfg.corename, "MENU", 0o644);
        let startup = t.path().join("startup.mgl");
        fs::write(&startup, "<mistergamedescription/>").unwrap();
        let mra = l.cfg.mgl_dir.join("Pacman.mra");
        fs::write(&mra, "<misterromdescription/>").unwrap();
        for kept in [&startup, &mra] {
            l.wait_until_menu_and_clean(&started(kept), Some(crate::test_support::WAIT))
                .unwrap();
            assert!(kept.exists(), "{}", kept.display());
        }
        // the launcher's MGL: removed (already gone is fine)
        for _ in 0..2 {
            l.wait_until_menu_and_clean(&started(&mgl), Some(crate::test_support::WAIT))
                .unwrap();
            assert!(!mgl.exists());
        }
    }

    #[test]
    fn launch_times_out_when_main_does_not_restart() {
        let t = tempfile::tempdir().unwrap();
        let mut l = test_launcher(t.path());
        l.cfg.check_installed = false;
        l.cfg.start_timeout = Duration::from_millis(50);
        crate::test_support::write_by_child(&l.cfg.corename, "MENU", 0o644);
        let fifo = l.writer.path().to_path_buf();
        let reader = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo)
            .unwrap();
        let drain = thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 1024];
            reader.read(&mut buf).unwrap()
        });
        let s = spec(r#"<system><name>x</name><mister rbf="_Console/X" type="f"/></system>"#);
        assert!(matches!(
            l.launch(&s, Path::new("/g/a.bin")),
            Err(MisterError::Timeout(_))
        ));
        assert!(drain.join().unwrap() > 0);
    }

    /// Main, played by a test at each start timeout of a launch
    /// ([`launch_in_steps`]).
    struct FakeMain<'a> {
        fifo: &'a mut fs::File,
        watcher: &'a CoreNameWatcher,
        corename: &'a Path,
        target: &'a Path,
    }

    impl FakeMain<'_> {
        /// Main reads its FIFO: the launch's `load_core`.
        fn read_command(&mut self) {
            let mut buf = [0u8; 1024];
            let n = self.fifo.read(&mut buf).unwrap();
            assert_eq!(
                String::from_utf8_lossy(&buf[..n]),
                format!("load_core {}\n", self.target.display())
            );
        }

        /// Main restarts with `core`: the start timeout's wait sees it
        /// (the real one, on the watcher).
        fn restart(&self, core: &str) -> Result<WaitResult> {
            crate::test_support::write_by_child(self.corename, core, 0o644);
            self.watcher.wait_write(Some(crate::test_support::WAIT))
        }
    }

    /// Launches a core, Main played by `main`: called at each start
    /// timeout of the wait for the restart (numbered from 1), it returns
    /// that start timeout's wait ([`WaitResult::Timeout`]: it passed).
    /// The start timeouts are counted, not timed: how late Main is does
    /// not depend on how fast the machine runs the test. Returns the
    /// launch's result, its target and the number of start timeouts.
    fn launch_in_steps(
        mut main: impl FnMut(u32, &mut FakeMain<'_>) -> Result<WaitResult>,
    ) -> (Result<LaunchOutcome>, PathBuf, u32) {
        let t = tempfile::tempdir().unwrap();
        let mut l = test_launcher(t.path());
        l.cfg.check_installed = false;
        crate::test_support::write_by_child(&l.cfg.corename, "MENU", 0o644);
        let mut fifo = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(l.writer.path())
            .unwrap();
        let s = spec(r#"<system><name>x</name><mister rbf="_Console/X" type="f"/></system>"#);
        let target = l.prepare(&s, Path::new("/g/a.bin")).unwrap();
        let mut steps = 0;
        let r = l.launch_target_with(&target, |watcher, step| {
            assert_eq!(step, l.cfg.start_timeout);
            steps += 1;
            let mut fake = FakeMain {
                fifo: &mut fifo,
                watcher,
                corename: &l.cfg.corename,
                target: &target,
            };
            main(steps, &mut fake)
        });
        (r, target, steps)
    }

    #[test]
    fn a_launch_main_reads_late_is_waited_for() {
        let (r, target, steps) = launch_in_steps(|step, main| match step {
            // Main busy: start timeouts pass, the command unread
            1 | 2 => Ok(WaitResult::Timeout),
            // it reads the command at last...
            3 => {
                main.read_command();
                Ok(WaitResult::Timeout)
            }
            // ...and loads the core within one more start timeout
            _ => main.restart("X"),
        });
        assert_eq!(
            r.unwrap(),
            LaunchOutcome::Started {
                core: "X".into(),
                loaded: target
            }
        );
        assert_eq!(steps, 4);
    }

    /// Once Main has read the command late, it gets one more start
    /// timeout, not more.
    #[test]
    fn a_late_read_gets_one_more_start_timeout() {
        let (r, _, steps) = launch_in_steps(|step, main| {
            if step == 3 {
                main.read_command();
            }
            Ok(WaitResult::Timeout)
        });
        assert!(matches!(r, Err(MisterError::Timeout(_))), "{r:?}");
        assert_eq!(steps, 4);
    }

    #[test]
    fn nothing_is_loaded_while_a_restart_is_pending() {
        use std::os::unix::fs::OpenOptionsExt;
        let t = tempfile::tempdir().unwrap();
        let mut l = test_launcher(t.path());
        l.cfg.check_installed = false;
        crate::test_support::write_by_child(&l.cfg.corename, "MENU", 0o644);
        // a reader that would see any command
        let reader = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(l.writer.path())
            .unwrap();
        let s = spec(r#"<system><name>x</name><mister rbf="_Console/X" type="f"/></system>"#);

        assert!(!reboot_pending());
        set_reboot_pending_for_tests(true);
        let r = l.launch(&s, Path::new("/g/a.bin"));
        set_reboot_pending_for_tests(false);
        assert!(matches!(r, Err(MisterError::RebootPending)), "{r:?}");
        assert_eq!(
            MisterError::RebootPending.to_string(),
            "a system update needs a restart first"
        );
        // no load_core written
        let mut buf = [0u8; 64];
        let mut reader = reader;
        assert!(
            reader
                .read(&mut buf)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
        );
    }

    #[test]
    fn state_load_keys_by_core_name() {
        let snes = state_load_keys("snes\n").expect("SNES");
        assert_eq!(snes.core, "SNES");
        assert_eq!(snes.keys[0], state_keys::F1);
        assert_eq!(snes.keys[3], state_keys::F4);
        assert!(state_load_keys("ao486").is_none());
        // nothing is sent for an unknown core or slot
        assert!(send_state_load("ao486", 1).is_ok());
        assert!(send_state_load("SNES", 0).is_ok());
        assert!(send_state_load("SNES", 5).is_ok());
    }

    #[test]
    fn pending_state_load_is_for_its_game_only() {
        let load = StateLoad {
            rom: PathBuf::from("/g/a.sfc"),
            slot: 2,
        };
        set_pending_state_load(Some(load.clone()));
        assert_eq!(take_state_load(Path::new("/g/a.sfc")), Some(load.clone()));
        // taken once
        assert_eq!(take_state_load(Path::new("/g/a.sfc")), None);
        // another game's launch drops it
        set_pending_state_load(Some(load));
        assert_eq!(take_state_load(Path::new("/g/b.sfc")), None);
        assert_eq!(take_state_load(Path::new("/g/a.sfc")), None);
    }

    /// Neo Geo ROM sets (`<slot romsets="1">`): a zip or a folder goes
    /// through the `.neo` slot (Main's `neogeo_romset_tx` loads either);
    /// the zip itself, never a member (it is not opened); a folder holding
    /// its own `romset.xml` through a path relative to the core's home
    /// folder, the only form in which Main finds that file.
    #[test]
    fn neogeo_romsets_go_through_the_romset_slot() {
        let s = spec(
            r#"<system><name>neogeo</name><mister rbf="_Console/NeoGeo" folder="NEOGEO">
                <slot ext=".neo" type="f" index="1" delay="1" romsets="1"/>
               </mister></system>"#,
        );
        assert!(s.lists_romsets());
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        // not a zip: it would fail if it were opened
        fs::write(root.join("mslug.zip"), b"not a zip").unwrap();
        fs::create_dir(root.join("mslug2")).unwrap();
        fs::create_dir(root.join("kof98")).unwrap();
        fs::write(root.join("kof98/romset.xml"), r#"<romset name="kof98"/>"#).unwrap();
        fs::write(root.join("blazstar.neo"), b"").unwrap();
        let item = |rom: &Path| match plan_with(
            &s,
            rom,
            PathStyle::Absolute,
            &GameChoice::default(),
            None,
        )
        .unwrap()
        {
            LaunchPlan::Mgl(mgl) => {
                assert_eq!(mgl.rbf, "_Console/NeoGeo");
                let xml = mgl.to_xml().unwrap();
                let file = xml.lines().find(|l| l.contains("<file")).unwrap();
                file.trim().to_owned()
            }
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        };
        let at = |name: &str| root.join(name);
        let r = root.display();
        assert_eq!(
            item(&at("mslug.zip")),
            format!(r#"<file delay="1" type="f" index="1" path="{r}/mslug.zip"/>"#)
        );
        assert_eq!(
            item(&at("mslug2")),
            format!(r#"<file delay="1" type="f" index="1" path="{r}/mslug2"/>"#)
        );
        assert_eq!(
            item(&at("kof98")),
            format!(r#"<file delay="1" type="f" index="1" path="../../../../..{r}/kof98"/>"#)
        );
        assert_eq!(
            item(&at("blazstar.neo")),
            format!(r#"<file delay="1" type="f" index="1" path="{r}/blazstar.neo"/>"#)
        );

        // without romsets="1", a zip is opened for its .neo member
        let plain = spec(
            r#"<system><name>neogeo</name><mister rbf="_Console/NeoGeo">
                <slot ext=".neo" type="f" index="1" delay="1"/>
               </mister></system>"#,
        );
        assert!(!plain.lists_romsets());
        assert!(
            plan_with(
                &plain,
                &at("mslug.zip"),
                PathStyle::Absolute,
                &GameChoice::default(),
                None
            )
            .is_err()
        );
    }

    /// The shipped system `name` of `resources/mister/es_systems.cfg`.
    fn shipped_spec(name: &str) -> MisterSpec {
        let xml = include_str!("../../../resources/mister/es_systems.cfg");
        let mut doc = crate::core::utils::pugixml::XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let list = doc.document_element().unwrap();
        let sys = list
            .children_named("system")
            .find(|s| s.child("name").is_some_and(|n| n.text().get() == name))
            .unwrap();
        MisterSpec::from_system_node(sys).unwrap().unwrap()
    }

    /// The two Neo Geo systems: the same folder, core and slot; every
    /// launch sets the core's "System Type", a console (AES) for `neogeo`,
    /// an arcade board (MVS) for `neogeomvs`, for a `.neo`, a zipped set
    /// and a set folder alike (Main applies the options when the core
    /// starts, before the MGL's file is loaded: `neogeo_romset_tx` then
    /// picks the BIOS from that bit, whatever the game's form). A game's
    /// own choice of the option still wins.
    #[test]
    fn neogeo_systems_set_the_system_type_at_every_launch() {
        let aes = shipped_spec("neogeo");
        let mvs = shipped_spec("neogeomvs");
        assert_eq!(aes.rbf, mvs.rbf);
        assert_eq!(aes.folders, mvs.folders);
        assert_eq!(aes.slots, mvs.slots);
        assert!(mvs.lists_romsets());

        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        fs::write(root.join("mslug.zip"), b"not a zip").unwrap();
        fs::create_dir(root.join("garou")).unwrap();
        fs::create_dir(root.join("kof98")).unwrap();
        fs::write(root.join("kof98/romset.xml"), r#"<romset name="kof98"/>"#).unwrap();
        fs::write(root.join("blazstar.neo"), b"").unwrap();
        let r = root.display();
        let xml = |spec: &MisterSpec, game: &str, choice: &GameChoice| match plan_with(
            spec,
            &root.join(game),
            PathStyle::Absolute,
            choice,
            None,
        )
        .unwrap()
        {
            LaunchPlan::Mgl(mgl) => mgl.to_xml().unwrap(),
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        };
        let expected = |file: &str, mode: &str| {
            format!(
                "<mistergamedescription>\n\
                 \t<rbf>_Console/NeoGeo</rbf>\n\
                 \t<file delay=\"1\" type=\"f\" index=\"1\" path=\"{file}\"/>\n\
                 \t<option name=\"System Type\" value=\"{mode}\"/>\n\
                 </mistergamedescription>\n"
            )
        };
        for (spec, mode) in [(&aes, "Console(AES)"), (&mvs, "Arcade(MVS)")] {
            let none = GameChoice::default();
            assert_eq!(
                xml(spec, "mslug.zip", &none),
                expected(&format!("{r}/mslug.zip"), mode)
            );
            assert_eq!(
                xml(spec, "garou", &none),
                expected(&format!("{r}/garou"), mode)
            );
            assert_eq!(
                xml(spec, "kof98", &none),
                expected(&format!("../../../../..{r}/kof98"), mode)
            );
            assert_eq!(
                xml(spec, "blazstar.neo", &none),
                expected(&format!("{r}/blazstar.neo"), mode)
            );
        }
        // the game's own option replaces the system's (labels compared as
        // Main does)
        let own = GameChoice {
            options: vec![MglOption {
                name: "system type".into(),
                value: "Arcade(MVS)".into(),
                page: None,
                default: false,
            }],
            ..GameChoice::default()
        };
        let x = xml(&aes, "mslug.zip", &own);
        assert_eq!(x.matches("<option").count(), 1);
        assert!(x.contains(r#"<option name="system type" value="Arcade(MVS)"/>"#));
    }

    /// Main_MiSTer before 20261203 reads the MGL but not its options: a
    /// system setting options at every launch is then reported (its
    /// `default="1"` options are only defaults); an unknown or non-date
    /// version is trusted.
    #[test]
    fn an_old_main_ignores_the_system_options() {
        assert!(main_ignores_mgl_options(Some("261010")));
        assert!(main_ignores_mgl_options(Some("261202")));
        assert!(!main_ignores_mgl_options(Some("261203")));
        assert!(!main_ignores_mgl_options(Some("270101")));
        assert!(!main_ignores_mgl_options(None));
        assert!(!main_ignores_mgl_options(Some("custom")));
        assert!(!main_ignores_mgl_options(Some("2612031")));

        let mvs = shipped_spec("neogeomvs");
        let ignored = options_ignored_by_main(&mvs, Some("261010"));
        assert_eq!(ignored.len(), 1);
        assert_eq!(
            (ignored[0].name.as_str(), ignored[0].value.as_str()),
            ("System Type", "Arcade(MVS)")
        );
        assert!(options_ignored_by_main(&mvs, Some("261203")).is_empty());
        assert!(options_ignored_by_main(&mvs, None).is_empty());
        assert_eq!(
            options_ignored_by_main(&shipped_spec("neogeo"), Some("261010")).len(),
            1
        );
        // no options, or defaults only: nothing to report
        assert!(options_ignored_by_main(&shipped_spec("nes"), Some("261010")).is_empty());
        let defaults = spec(
            r#"<system><name>x</name><mister rbf="_Console/X" type="f" index="1">
                <option name="Region" value="PAL" default="1"/>
               </mister></system>"#,
        );
        assert!(options_ignored_by_main(&defaults, Some("261010")).is_empty());
        // a direct launch has no MGL
        let direct = spec(
            r#"<system><name>x</name><mister mode="direct">
                <option name="Region" value="PAL"/>
               </mister></system>"#,
        );
        assert!(options_ignored_by_main(&direct, Some("261010")).is_empty());
    }
}
