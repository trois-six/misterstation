//! Port of `es-core/src/platform.{h,cpp}` (Linux branch).
//!
//! `quitES` pushes an `SDL_QUIT` event in ES. Event sources are pluggable
//! here (`core::backend`), so the request is recorded instead and the main
//! loop must poll [`take_pushed_quit_event`] together with the backend's
//! events and treat `true` exactly like [`Event::Quit`](crate::core::backend::Event::Quit).

use std::ffi::CString;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use super::test_lock;

/// `enum QuitMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum QuitMode {
    #[default]
    Quit = 0,
    Restart = 1,
    Shutdown = 2,
    Reboot = 3,
}

impl QuitMode {
    fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Restart,
            2 => Self::Shutdown,
            3 => Self::Reboot,
            _ => Self::Quit,
        }
    }
}

/// `quitMode`.
static QUIT_MODE: AtomicI32 = AtomicI32::new(QuitMode::Quit as i32);
/// The `SDL_QUIT` event pushed by [`quit_es`], not consumed yet.
static QUIT_EVENT_PENDING: AtomicBool = AtomicBool::new(false);

/// MiSTerStation addition: the platform's own power-off and reboot, used
/// instead of `sudo shutdown` where that command does not exist (MiSTer
/// Linux). Set once at startup.
#[derive(Debug, Clone, Copy)]
pub struct PowerCommands {
    pub shutdown: fn() -> i32,
    pub restart: fn() -> i32,
}

static POWER_COMMANDS: std::sync::OnceLock<PowerCommands> = std::sync::OnceLock::new();

/// Installs the platform's power commands (first call wins).
pub fn set_power_commands(commands: PowerCommands) {
    let _ = POWER_COMMANDS.set(commands);
}

/// `runShutdownCommand`.
fn run_shutdown_command() -> i32 {
    if let Some(commands) = POWER_COMMANDS.get() {
        return (commands.shutdown)();
    }
    run_system_command(quit_files(QuitMode::Shutdown, super::installation::is_batocera()).1)
}

/// `runRestartCommand`.
fn run_restart_command() -> i32 {
    if let Some(commands) = POWER_COMMANDS.get() {
        return (commands.restart)();
    }
    run_system_command(quit_files(QuitMode::Reboot, super::installation::is_batocera()).1)
}

/// The flag file `processQuitMode` leaves for the script that started ES,
/// and the power command (empty for a restart or a quit): ES's, or on a
/// Batocera installation Batocera's (`/tmp/restart.please`,
/// `/tmp/reboot.please`, `/tmp/shutdown.please`, which Batocera's launcher
/// `emulationstation-standalone` reads to stop restarting ES, and
/// `shutdown` without `sudo`, which Batocera does not have: it runs as
/// root).
pub fn quit_files(mode: QuitMode, batocera: bool) -> (&'static str, &'static str) {
    match (mode, batocera) {
        (QuitMode::Restart, false) => ("/tmp/es-restart", ""),
        (QuitMode::Reboot, false) => ("/tmp/es-sysrestart", "sudo shutdown -r now"),
        (QuitMode::Shutdown, false) => ("/tmp/es-shutdown", "sudo shutdown -h now"),
        (QuitMode::Restart, true) => ("/tmp/restart.please", ""),
        (QuitMode::Reboot, true) => ("/tmp/reboot.please", "shutdown -r now"),
        (QuitMode::Shutdown, true) => ("/tmp/shutdown.please", "shutdown -P -h now"),
        (QuitMode::Quit, _) => ("", ""),
    }
}

/// `runSystemCommand`: C `system()`; returns its raw wait status (`-1` if
/// the shell could not be run). Like `c_str()`, the command ends at its
/// first NUL.
pub fn run_system_command(cmd_utf8: &str) -> i32 {
    let cmd = cmd_utf8.split('\0').next().unwrap_or("");
    let Ok(cmd) = CString::new(cmd) else {
        return -1;
    };
    // SAFETY: `cmd` is a valid NUL-terminated string.
    unsafe { libc::system(cmd.as_ptr()) }
}

/// The shell of the game command [`run_game_command`] runs, 0 when none.
static GAME_PROCESS: AtomicI32 = AtomicI32::new(0);

/// MiSTerStation addition: [`run_system_command`] for a game, whose shell
/// is recorded while it runs ([`game_process`]) so that the web API's
/// `/emukill` ends the game alone. Same wait status as `system()`, and as
/// `system()` does in its caller, `SIGINT` and `SIGQUIT` are ignored here
/// while the command runs (the game gets them, the frontend does not).
pub fn run_game_command(cmd_utf8: &str) -> i32 {
    use std::os::unix::process::ExitStatusExt;

    let cmd = cmd_utf8.split('\0').next().unwrap_or("");
    let mut child = match std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(cmd)
        .spawn()
    {
        Ok(child) => child,
        // `system()`: a shell that cannot run is exit status 127
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return 127 << 8,
        Err(_) => return -1,
    };
    let _interrupts = IgnoredInterrupts::new();
    GAME_PROCESS.store(child.id() as i32, Ordering::Release);
    let status = child.wait();
    GAME_PROCESS.store(0, Ordering::Release);
    status.map_or(-1, ExitStatusExt::into_raw)
}

/// The pid of the shell of the game [`run_game_command`] runs.
pub fn game_process() -> Option<i32> {
    match GAME_PROCESS.load(Ordering::Acquire) {
        0 => None,
        pid => Some(pid),
    }
}

/// `SIGINT` and `SIGQUIT` ignored while alive, their handlers restored on
/// drop (what `system()` does in its caller while the command runs).
struct IgnoredInterrupts([libc::sigaction; 2]);

impl IgnoredInterrupts {
    fn new() -> Self {
        // SAFETY: zeroed `sigaction`s are valid values; `sigaction` gets
        // valid pointers and stores the previous handlers in `old`.
        unsafe {
            let mut ignore: libc::sigaction = std::mem::zeroed();
            ignore.sa_sigaction = libc::SIG_IGN;
            libc::sigemptyset(&raw mut ignore.sa_mask);
            let mut old: [libc::sigaction; 2] = std::mem::zeroed();
            libc::sigaction(libc::SIGINT, &raw const ignore, &raw mut old[0]);
            libc::sigaction(libc::SIGQUIT, &raw const ignore, &raw mut old[1]);
            Self(old)
        }
    }
}

impl Drop for IgnoredInterrupts {
    fn drop(&mut self) {
        // SAFETY: restores the handlers `new` read, from valid pointers.
        unsafe {
            libc::sigaction(libc::SIGINT, &raw const self.0[0], std::ptr::null_mut());
            libc::sigaction(libc::SIGQUIT, &raw const self.0[1], std::ptr::null_mut());
        }
    }
}

/// `quitES(mode = QUIT)`: records the mode and requests the main loop to
/// quit (ES pushes `SDL_QUIT`).
pub fn quit_es(mode: QuitMode) -> i32 {
    test_lock::assert_held("platform::quit_es");
    QUIT_MODE.store(mode as i32, Ordering::SeqCst);
    QUIT_EVENT_PENDING.store(true, Ordering::SeqCst);
    0
}

/// Consumes the quit event pushed by [`quit_es`] (`SDL_PollEvent`
/// returning that `SDL_QUIT`).
pub fn take_pushed_quit_event() -> bool {
    test_lock::assert_held("platform::take_pushed_quit_event");
    QUIT_EVENT_PENDING.swap(false, Ordering::SeqCst)
}

/// The mode recorded by the last [`quit_es`].
pub fn get_quit_mode() -> QuitMode {
    test_lock::assert_read("platform::get_quit_mode");
    QuitMode::from_i32(QUIT_MODE.load(Ordering::SeqCst))
}

/// `touch`: creates the file if needed (`open(O_CREAT|O_WRONLY, 0644)`),
/// without truncating it.
fn touch(filename: &str) {
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o644)
        .open(filename);
}

/// `processQuitMode`: called once the main loop has ended.
pub fn process_quit_mode() {
    let mode = get_quit_mode();
    // the flag files: ES's, or Batocera's on a Batocera installation
    let flag = quit_files(mode, super::installation::is_batocera()).0;
    match mode {
        QuitMode::Restart => {
            log::info!("Restarting MiSTerStation");
            touch(flag);
        }
        QuitMode::Reboot => {
            log::info!("Rebooting system");
            touch(flag);
            run_restart_command();
        }
        QuitMode::Shutdown => {
            log::info!("Shutting system down");
            touch(flag);
            run_shutdown_command();
        }
        QuitMode::Quit => {
            // No-op to prevent compiler warnings
            // If we reach here, it is not a RESTART, REBOOT,
            // or SHUTDOWN. Basically a normal exit.
        }
    }
}

// ---- MiSTerStation additions (Batocera's features) ----------------------

/// The flag file written once the UI is up, for boot scripts (Batocera's
/// `ApiSystem::setReadyFlag`; a boot video started with `--video` stops
/// when it appears).
pub const READY_FLAG_PATH: &str = "/tmp/emulationstation.ready";

/// Creates (empty) or, with `ready == false`, removes the ready flag file.
pub fn set_ready_flag(ready: bool) {
    set_ready_flag_at(READY_FLAG_PATH, ready);
}

/// [`set_ready_flag`] for a given file.
pub fn set_ready_flag_at(path: &str, ready: bool) {
    if !ready {
        let _ = std::fs::remove_file(path);
        return;
    }

    if let Err(e) = std::fs::File::create(path) {
        log::warn!("Cannot write the ready flag {path}: {e}");
    }
}

/// Whether the ready flag file exists (a `stat` each call: not cached like
/// `file_system_util::exists`, since another process writes it).
pub fn is_ready_flag_set() -> bool {
    is_ready_flag_set_at(READY_FLAG_PATH)
}

/// [`is_ready_flag_set`] for a given file.
pub fn is_ready_flag_set_at(path: &str) -> bool {
    std::fs::metadata(path).is_ok()
}

/// The quit request, saved and restored by the test lock.
#[cfg(test)]
pub(crate) type TestState = (i32, bool);

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    (
        QUIT_MODE.load(Ordering::SeqCst),
        QUIT_EVENT_PENDING.load(Ordering::SeqCst),
    )
}

#[cfg(test)]
pub(crate) fn restore_test_state((mode, pending): TestState) {
    QUIT_MODE.store(mode, Ordering::SeqCst);
    QUIT_EVENT_PENDING.store(pending, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_files_follow_the_installation() {
        assert_eq!(
            quit_files(QuitMode::Restart, false),
            ("/tmp/es-restart", "")
        );
        assert_eq!(
            quit_files(QuitMode::Reboot, false),
            ("/tmp/es-sysrestart", "sudo shutdown -r now")
        );
        assert_eq!(
            quit_files(QuitMode::Shutdown, false),
            ("/tmp/es-shutdown", "sudo shutdown -h now")
        );
        // Batocera's launcher stops restarting ES on these flags
        assert_eq!(
            quit_files(QuitMode::Restart, true),
            ("/tmp/restart.please", "")
        );
        assert_eq!(
            quit_files(QuitMode::Reboot, true),
            ("/tmp/reboot.please", "shutdown -r now")
        );
        assert_eq!(
            quit_files(QuitMode::Shutdown, true),
            ("/tmp/shutdown.please", "shutdown -P -h now")
        );
        assert_eq!(quit_files(QuitMode::Quit, true), ("", ""));
    }

    #[test]
    fn system_command_status() {
        assert_eq!(run_system_command("true"), 0);
        let status = run_system_command("exit 3");
        assert_eq!(libc::WEXITSTATUS(status), 3);
        assert_eq!(run_system_command("true\0false"), 0);
    }

    #[test]
    fn quit_event() {
        let _lock = crate::core::test_lock::lock();
        assert!(!take_pushed_quit_event());
        assert_eq!(quit_es(QuitMode::Quit), 0);
        assert_eq!(get_quit_mode(), QuitMode::Quit);
        assert!(take_pushed_quit_event());
        assert!(!take_pushed_quit_event());
        // a plain quit has nothing to do
        process_quit_mode();
    }

    #[test]
    fn ready_flag() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("emulationstation.ready");
        let path = path.to_str().unwrap();
        assert!(!is_ready_flag_set_at(path));
        set_ready_flag_at(path, false);
        assert!(!is_ready_flag_set_at(path));
        set_ready_flag_at(path, true);
        assert!(is_ready_flag_set_at(path));
        assert_eq!(std::fs::metadata(path).unwrap().len(), 0);
        set_ready_flag_at(path, true);
        set_ready_flag_at(path, false);
        assert!(!is_ready_flag_set_at(path));
        assert_eq!(READY_FLAG_PATH, "/tmp/emulationstation.ready");
    }

    #[test]
    fn touch_creates_without_truncating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f").to_str().unwrap().to_owned();
        touch(&path);
        assert!(std::fs::metadata(&path).unwrap().len() == 0);
        std::fs::write(&path, "x").unwrap();
        touch(&path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
    }
}
