//! Port of `es-core/src/Scripting.{h,cpp}`: user scripts run on events,
//! with Batocera's event scripts (features X1-X4).
//!
//! For an event `name`, every executable file of the `name/` folder of each
//! script folder is run through the shell with the non-empty leading
//! arguments appended (ES), then every single script of the script folders
//! themselves (`.sh`, `.py`... directly in a script folder) is run with the
//! event name as its first argument (Batocera). The script folders are
//! `<exe dir>/scripts`, `~/.emulationstation/scripts` (ES) and
//! `/var/run/emulationstation/scripts` (Batocera, for scripts installed at
//! run time), each folder's files sorted by name.
//!
//! The events of ES are fired with ES's names and arguments; Batocera's
//! (`game-selected`, `system-selected`, `start`, `screensaver-start
//! <behavior>`...) are fired too, by the views and the startup code, so
//! existing scripts of both work unchanged.
//!
//! Batocera: scripts run in the background (fire and forget), their output
//! going to `es_script_stdout.log` and `es_script_stderr.log` in the log
//! folder. Only the events whose caller depends on the scripts having run
//! wait for them, as ES does for every event ([`waits_for`]): then the first
//! failing script ends the event and its status is returned.
//!
//! Lean (ES stats two folders on every event, Batocera lists three folders
//! and forks on every cursor move): the script folders are listed once, at
//! the first event, and again only after inotify reported a change in them
//! (one non-blocking `read` per event, no thread, no timer); an event
//! without a script costs that `read` and one hash lookup, allocates
//! nothing and runs nothing. Consecutive identical `-selected` events are
//! run once (Batocera does it on Windows), and background scripts are
//! reaped without waiting at the next events.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::paths;
use super::platform;
use super::utils::file_system_util;

/// Batocera's run-time script folder (on tmpfs: scripts installed by
/// services while the system runs).
const RUN_SCRIPTS_DIR: &str = "/var/run/emulationstation/scripts";

/// Batocera's `_supportedExtensions`: the files of a script folder run as
/// single scripts (compared lowercase).
const SINGLE_SCRIPT_EXTENSIONS: [&str; 6] = [".exe", ".cmd", ".bat", ".ps1", ".sh", ".py"];

/// The scripts' standard output and error, in the log folder (Batocera).
const STDOUT_LOG: &str = "es_script_stdout.log";
const STDERR_LOG: &str = "es_script_stderr.log";

/// The events whose scripts are waited for, as ES waits for all of them:
/// `sleep` (its status decides whether the screensaver stops),
/// `game-start` and `game-end` (the game starts after the first and the UI
/// comes back after the second, so a script prepares or restores the
/// system around the game; the UI is down meanwhile) and `quit`, `reboot`,
/// `shutdown` (Batocera waits for `quit`; MiSTerStation exits or the
/// system goes down right after, which would kill a background script).
/// Every other event runs its scripts in the background (Batocera).
pub fn waits_for(event_name: &str) -> bool {
    matches!(
        event_name,
        "sleep" | "game-start" | "game-end" | "quit" | "reboot" | "shutdown"
    )
}

/// `fireEvent(eventName, arg1 = "", arg2 = "", arg3 = "", arg4 = "")`:
/// `args` holds `arg1..arg4` (missing ones are `""`, extra ones ignored).
/// For a waited event ([`waits_for`]), returns the status of the last
/// script run (0 if none ran or all succeeded); otherwise 0.
///
/// ES quirk: an empty argument hides all the following ones.
///
/// ES bug fixed: ES wraps the arguments in double quotes without escaping
/// them and leaves the script path bare, so the shell expanded `$`, `` ` ``
/// and `\` in game names and paths (`Ca$h` reached the script as `Ca`, a
/// name could run commands) and a `"` or a space in the path broke the
/// command. Both are quoted with [`shell_quote`] (Batocera instead deletes
/// the `"` of the arguments; they are kept here).
pub fn fire_event(event_name: &str, args: &[&str]) -> i32 {
    let arg = |i: usize| args.get(i).copied().unwrap_or("");
    let args = [arg(0), arg(1), arg(2), arg(3)];

    log::debug!("fireEvent: {event_name} {} {}", args[0], args[1]);

    let mut scripts = lock();
    let registry = Registry::current(&mut scripts);
    registry.reap();
    if !registry.has_scripts(event_name) {
        return 0;
    }

    // Batocera: a selection already announced is not announced again
    // (consecutive identical "-selected" events)
    let key = event_key(event_name, &args);
    if event_name.ends_with("-selected") && key == registry.last_event {
        return 0;
    }
    registry.last_event = key;
    registry.truncate_logs();

    let commands: Vec<String> = registry
        .scripts(event_name)
        .map(|(script, single)| registry.command(script, single.then_some(event_name), &args))
        .collect();

    if !waits_for(event_name) {
        for command in commands {
            log::debug!("executing: {command}");
            match Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("exec {command}"))
                .spawn()
            {
                Ok(child) => {
                    registry.children.push(child);
                    CHILDREN.store(
                        registry.children.len(),
                        std::sync::atomic::Ordering::Release,
                    );
                }
                Err(e) => log::warn!("{command} could not be started: {e}"),
            }
        }
        return 0;
    }

    // The scripts run without the lock: another thread's event must not
    // wait for them.
    drop(scripts);

    let mut ret = 0;
    // loop over found script paths per event and over scripts found in eventName folder.
    for script in &commands {
        log::debug!("executing: {script}");
        ret = platform::run_system_command(script);
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if ret != 0 {
            log::warn!(
                "{script} failed with exit code != 0. Terminating processing for this event."
            );
            if errno == libc::ENOENT {
                // SAFETY: strerror returns a valid NUL-terminated string.
                let message = unsafe { CStr::from_ptr(libc::strerror(errno)) }.to_string_lossy();
                log::warn!("Exit code: {errno} ({message})");
                log::warn!(
                    "It is not executable by the current user (usually 'pi'). Review file permissions."
                );
            }
            return ret;
        }
    }
    ret
}

/// Batocera's `game-selected` event (`FileData::setSelectedGame`): the
/// game list's cursor stopped on a game, or the screensaver shows one.
/// `system` is the game's own system (not the collection it is shown in).
pub fn fire_game_selected(system: &str, path: &str, name: &str) {
    fire_event("game-selected", &[system, path, name]);
}

/// Batocera's `system-selected` event: the system carousel stopped on a
/// system, or the system view was entered.
pub fn fire_system_selected(system: &str) {
    fire_event("system-selected", &[system]);
}

/// The identity of an event, compared for the `-selected` deduplication.
fn event_key(event_name: &str, args: &[&str; 4]) -> String {
    let mut key = event_name.to_owned();
    for a in args.iter().take_while(|a| !a.is_empty()) {
        key.push('\0');
        key.push_str(a);
    }
    key
}

/// `value` in double quotes, with the characters the shell still
/// interprets there (`\`, `"`, `$`, `` ` ``) escaped: `system()` passes it
/// on verbatim.
pub(crate) fn shell_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for c in value.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

// ---------------------------------------------------------------------------
// The script registry
// ---------------------------------------------------------------------------

static SCRIPTS: Mutex<Option<Registry>> = Mutex::new(None);

/// Background scripts started and not reaped yet (read without the lock
/// by [`reap_children`]).
static CHILDREN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Reaps the background scripts that ended: called by the main loop
/// before it waits for events, so a finished script does not stay a
/// zombie until the next scripted event. One atomic load when none runs.
pub fn reap_children() {
    if CHILDREN.load(std::sync::atomic::Ordering::Acquire) == 0 {
        return;
    }
    if let Some(registry) = lock().as_mut() {
        registry.reap();
    }
}

fn lock() -> MutexGuard<'static, Option<Registry>> {
    SCRIPTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The script folders that exist and their scripts, kept until inotify
/// reports a change.
struct Registry {
    /// The script folders, in order (ES's two, then Batocera's), each once.
    roots: Vec<String>,
    /// Event name -> the executable files of its folders (folders in
    /// order, each sorted); events without a script are absent.
    events: HashMap<String, Vec<String>>,
    /// Batocera's single scripts (files of the script folders themselves).
    singles: Vec<String>,
    /// The scripts' standard output and error logs.
    logs: [String; 2],
    /// The `>>` and `2>>` redirections of every command.
    redirections: String,
    /// The change watch; `None` when inotify is unavailable (the folders
    /// are then listed at every event, like ES).
    watcher: Option<Watcher>,
    /// Background scripts not reaped yet.
    children: Vec<Child>,
    /// Batocera's `_lastCommand`: the last event that ran scripts.
    last_event: String,
}

impl Registry {
    /// The registry of the current folders: built at the first event, again
    /// when the folders changed or the home or binary folder moved.
    fn current(slot: &mut Option<Registry>) -> &mut Registry {
        let roots = script_roots();
        let stale = match slot {
            Some(r) => r.roots != roots || r.watcher.as_ref().is_none_or(Watcher::changed),
            None => true,
        };
        if stale {
            let previous = slot.take();
            let mut registry = Registry::list(roots);
            if let Some(previous) = previous {
                registry.children = previous.children;
                registry.last_event = previous.last_event;
            }
            *slot = Some(registry);
        }
        slot.as_mut().expect("the registry was just built")
    }

    /// Lists the script folders (watched first, so that no change is
    /// missed).
    fn list(roots: Vec<String>) -> Registry {
        let mut watcher = Watcher::new();
        let mut events: HashMap<String, Vec<String>> = HashMap::new();
        let mut singles = Vec::new();

        for root in &roots {
            if let Some(w) = &mut watcher
                && !w.watch_root(root)
            {
                watcher = None;
            }
            for entry in file_system_util::get_dir_content(root, false) {
                if file_system_util::is_directory(&entry) {
                    if let Some(w) = &mut watcher
                        && !w.watch(&entry)
                    {
                        watcher = None;
                    }
                    let scripts = executable_scripts(&entry);
                    if !scripts.is_empty() {
                        let name = file_system_util::get_file_name(&entry);
                        events.entry(name).or_default().extend(scripts);
                    }
                } else if is_single_script(&entry) {
                    if file_system_util::is_executable(&entry) {
                        singles.push(entry);
                    } else {
                        log::warn!("{entry} is not executable. Review file permissions.");
                    }
                }
            }
        }

        let log = paths::get().log.clone();
        let logs = [format!("{log}/{STDOUT_LOG}"), format!("{log}/{STDERR_LOG}")];
        let redirections = format!(" >>{} 2>>{}", shell_quote(&logs[0]), shell_quote(&logs[1]));
        Registry {
            roots,
            events,
            singles,
            logs,
            redirections,
            watcher,
            children: Vec::new(),
            last_event: String::new(),
        }
    }

    /// True when `event_name` has a script to run (one hash lookup).
    fn has_scripts(&self, event_name: &str) -> bool {
        !self.singles.is_empty() || self.events.contains_key(event_name)
    }

    /// The scripts of `event_name`, each with `true` for a single script.
    fn scripts<'a>(&'a self, event_name: &str) -> impl Iterator<Item = (&'a str, bool)> {
        let folder = self.events.get(event_name).into_iter().flatten();
        folder
            .map(|s| (s.as_str(), false))
            .chain(self.singles.iter().map(|s| (s.as_str(), true)))
    }

    /// The shell command running `script`: `event` first for a single
    /// script, then the non-empty leading arguments, then the log
    /// redirections.
    fn command(&self, script: &str, event: Option<&str>, args: &[&str; 4]) -> String {
        let mut command = shell_quote(script);
        if let Some(event) = event {
            command.push(' ');
            command.push_str(&shell_quote(event));
        }
        for a in args.iter().take_while(|a| !a.is_empty()) {
            command.push(' ');
            command.push_str(&shell_quote(a));
        }
        command.push_str(&self.redirections);
        command
    }

    /// Empties the logs: they hold the output of the last event that ran
    /// scripts (Batocera's `>` per script).
    ///
    /// Batocera bug fixed: each of Batocera's scripts truncates the logs
    /// when it starts, so the scripts of one event, running at the same
    /// time, erased each other's output; the logs are emptied once per
    /// event and the scripts append to them.
    fn truncate_logs(&self) {
        for log in &self.logs {
            if let Err(e) = std::fs::File::create(log) {
                log::warn!("Scripting: cannot write {log}: {e}");
            }
        }
    }

    /// Reaps the background scripts that ended (no wait).
    fn reap(&mut self) {
        if !self.children.is_empty() {
            self.children
                .retain_mut(|c| matches!(c.try_wait(), Ok(None)));
            CHILDREN.store(self.children.len(), std::sync::atomic::Ordering::Release);
        }
    }
}

/// The script folders: `<exe dir>/scripts`, `~/.emulationstation/scripts`
/// and Batocera's run-time folder.
///
/// ES bug fixed: when the binary is in `~/.emulationstation`, ES looked in
/// the same folder twice and ran its scripts twice; each folder is used
/// once (Batocera).
///
/// On a Batocera installation, Batocera's folders and order: the
/// configuration folder's `scripts`, `/usr/share/emulationstation/scripts`,
/// then the run-time folder.
fn script_roots() -> Vec<String> {
    if super::installation::is_batocera() {
        let p = paths::get();
        return distinct_roots([
            p.user_emulation_station.clone() + "/scripts",
            p.emulation_station.clone() + "/scripts",
            run_scripts_dir(),
        ]);
    }
    distinct_roots([
        file_system_util::get_exe_path() + "/scripts",
        file_system_util::get_home_path() + "/.emulationstation/scripts",
        run_scripts_dir(),
    ])
}

/// The non-empty folders of `candidates`, each once, in order.
fn distinct_roots(candidates: [String; 3]) -> Vec<String> {
    let mut roots = Vec::with_capacity(3);
    for root in candidates {
        if !root.is_empty() && !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

#[cfg(not(test))]
fn run_scripts_dir() -> String {
    RUN_SCRIPTS_DIR.to_owned()
}

#[cfg(test)]
fn run_scripts_dir() -> String {
    tests::RUN_DIR.with(|d| d.borrow().clone())
}

/// The executable files of an event folder, sorted.
fn executable_scripts(dir: &str) -> Vec<String> {
    let mut scripts = file_system_util::get_dir_content(dir, false);
    scripts.retain(|it| {
        if file_system_util::is_executable(it) {
            return true;
        }
        if !file_system_util::is_directory(it) {
            log::warn!("{it} is not executable. Review file permissions.");
        }
        false
    });
    scripts
}

/// A file of a script folder run as a single script (Batocera's extension
/// test).
fn is_single_script(path: &str) -> bool {
    let ext = file_system_util::get_extension(path).to_lowercase();
    SINGLE_SCRIPT_EXTENSIONS.contains(&ext.as_str())
}

// ---------------------------------------------------------------------------
// The change watch
// ---------------------------------------------------------------------------

/// What changes the scripts: a file or folder added, removed, renamed or
/// made (non-)executable, or a watched folder going away.
const WATCH_MASK: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_ATTRIB
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF
    | libc::IN_ONLYDIR;

/// An inotify descriptor watching the script folders and their event
/// folders; a missing script folder is waited for on its nearest existing
/// parent, by name.
struct Watcher {
    fd: OwnedFd,
    /// Watches of a missing folder's parent: descriptor and the name of
    /// the child that matters.
    parents: Vec<(i32, Vec<u8>)>,
}

impl Watcher {
    fn new() -> Option<Self> {
        // SAFETY: plain syscall; the descriptor is owned below.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            log::warn!(
                "Scripting: inotify unavailable ({}), the script folders are listed at every event",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(Self {
            // SAFETY: `fd` is a new descriptor nobody else owns.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            parents: Vec::new(),
        })
    }

    /// Watches `dir`; false on failure.
    fn watch(&mut self, dir: &str) -> bool {
        self.add(dir, WATCH_MASK).is_some()
    }

    /// Watches a script folder, or, when it does not exist, its nearest
    /// existing parent for the creation of the next path component.
    fn watch_root(&mut self, root: &str) -> bool {
        if file_system_util::is_directory(root) {
            return self.watch(root);
        }
        let mut child = root.trim_end_matches('/');
        while let Some(slash) = child.rfind('/') {
            let parent = if slash == 0 { "/" } else { &child[..slash] };
            if file_system_util::is_directory(parent) {
                let name = child.as_bytes()[slash + 1..].to_vec();
                let Some(wd) = self.add(parent, WATCH_MASK) else {
                    return false;
                };
                self.parents.push((wd, name));
                return true;
            }
            child = &child[..slash];
        }
        true
    }

    fn add(&mut self, dir: &str, mask: u32) -> Option<i32> {
        let path = CString::new(dir).ok()?;
        // SAFETY: valid descriptor and NUL-terminated path.
        let wd = unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), path.as_ptr(), mask) };
        if wd < 0 {
            log::warn!(
                "Scripting: cannot watch {dir} ({}), the script folders are listed at every event",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(wd)
    }

    /// Drains the pending notifications (non-blocking); true if one of them
    /// may change the scripts.
    fn changed(&self) -> bool {
        // aligned for `inotify_event`
        let mut buf = [0u64; 512];
        let mut changed = false;
        loop {
            // SAFETY: valid descriptor and buffer of the given size.
            let n = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    std::mem::size_of_val(&buf),
                )
            };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                // EAGAIN: drained. Another error: list again to be safe.
                return changed || e.kind() != std::io::ErrorKind::WouldBlock;
            }
            if n == 0 {
                return changed;
            }
            // SAFETY: the kernel wrote `n` bytes of whole events.
            let bytes =
                unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n as usize) };
            changed |= self.relevant(bytes);
        }
    }

    /// True if one of the events in `bytes` may change the scripts.
    fn relevant(&self, bytes: &[u8]) -> bool {
        let header = std::mem::size_of::<libc::inotify_event>();
        let mut offset = 0;
        let mut changed = false;
        while offset + header <= bytes.len() {
            // SAFETY: a whole header is in bounds; read unaligned.
            let event: libc::inotify_event =
                unsafe { std::ptr::read_unaligned(bytes[offset..].as_ptr().cast()) };
            let name_start = offset + header;
            let name_end = (name_start + event.len as usize).min(bytes.len());
            let name = &bytes[name_start..name_end];
            let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
            offset = name_end;

            changed |= match self.parents.iter().find(|(wd, _)| *wd == event.wd) {
                // a parent of a missing folder: only that folder matters
                Some((_, wanted)) => {
                    name == wanted.as_slice() || event.mask & libc::IN_IGNORED != 0
                }
                // a script folder or an event folder, or the queue overflowed
                None => true,
            };
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;

    thread_local! {
        /// The run-time script folder of the tests (none by default: the
        /// real `/var/run` is never read).
        pub(super) static RUN_DIR: RefCell<String> = const { RefCell::new(String::new()) };
    }

    fn script(path: &str, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A temporary home with `~/.emulationstation`; returns its path.
    fn home(dir: &tempfile::TempDir) -> String {
        let home = dir.path().to_str().unwrap().to_owned();
        std::fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        set_home_path(&home);
        home
    }

    /// Waits (up to 5 s) for the background scripts to write `path`.
    fn wait_for(path: &str, expected: &str) -> String {
        for _ in 0..500 {
            if let Ok(text) = std::fs::read_to_string(path)
                && text == expected
            {
                return text;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn runs_scripts_in_order_with_arguments() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let scripts = format!("{home}/.emulationstation/scripts/game-start");
        std::fs::create_dir_all(&scripts).unwrap();
        let out = format!("{home}/out");
        script(
            &format!("{scripts}/b.sh"),
            &format!("echo \"b:$#:$1:$2:$3\" >> {out}"),
        );
        script(
            &format!("{scripts}/a.sh"),
            &format!("echo \"a:$#:$1:$2:$3\" >> {out}"),
        );
        std::fs::write(format!("{scripts}/c.txt"), "not executable").unwrap();

        assert_eq!(
            fire_event("game-start", &["/roms/x y.sfc", "", "ignored"]),
            0
        );
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "a:1:/roms/x y.sfc::\nb:1:/roms/x y.sfc::\n"
        );

        script(&format!("{scripts}/a.sh"), "exit 2");
        std::fs::remove_file(&out).unwrap();
        assert_ne!(fire_event("game-start", &[]), 0);
        // the failure stops the event: b.sh did not run
        assert!(!std::path::Path::new(&out).exists());

        assert_eq!(fire_event("no-such-event", &["x"]), 0);
    }

    #[test]
    fn arguments_and_paths_reach_the_script_verbatim() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = format!("{}/my \"home\"", dir.path().to_str().unwrap());
        std::fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        set_home_path(&home);
        let scripts = format!("{home}/.emulationstation/scripts/game-end");
        std::fs::create_dir_all(&scripts).unwrap();
        let out = format!("{}/out", dir.path().to_str().unwrap());
        script(
            &format!("{scripts}/a b.sh"),
            &format!("printf '%s|%s|%s|%s' \"$1\" \"$2\" \"$3\" \"$4\" > {out}"),
        );
        // ES bug fixed: ES ran `.../my "home"/.../a b.sh "Ca$h"...`
        let args = ["Ca$h", "a \"b\" c", "`touch x` $(id) \\n", "it's"];
        assert_eq!(fire_event("game-end", &args), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), args.join("|"));
        assert_eq!(shell_quote("a$b"), "\"a\\$b\"");
    }

    #[test]
    fn background_events_do_not_wait_and_log_the_output() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let scripts = format!("{home}/.emulationstation/scripts/game-select");
        std::fs::create_dir_all(&scripts).unwrap();
        let out = format!("{home}/out");
        // the second script runs although the first fails: nothing waits
        script(
            &format!("{scripts}/a.sh"),
            "echo to-stdout; echo to-stderr >&2; exit 3",
        );
        script(
            &format!("{scripts}/b.sh"),
            &format!("sleep 1; echo \"$1:$2:$3:$4\" > {out}"),
        );

        let start = std::time::Instant::now();
        assert_eq!(
            fire_event("game-select", &["snes", "/r/a.sfc", "A", "input"]),
            0
        );
        // the UI thread did not wait for b.sh's second
        assert!(start.elapsed() < std::time::Duration::from_millis(800));
        assert!(!std::path::Path::new(&out).exists());
        assert_eq!(
            wait_for(&out, "snes:/r/a.sfc:A:input\n"),
            "snes:/r/a.sfc:A:input\n"
        );

        let log = format!("{home}/.emulationstation");
        assert_eq!(
            wait_for(&format!("{log}/es_script_stdout.log"), "to-stdout\n"),
            "to-stdout\n"
        );
        assert_eq!(
            wait_for(&format!("{log}/es_script_stderr.log"), "to-stderr\n"),
            "to-stderr\n"
        );

        // the main loop's idle path reaps the ended scripts (no zombies
        // until the next event)
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            reap_children();
            if CHILDREN.load(std::sync::atomic::Ordering::Acquire) == 0 {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "not reaped");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(lock().as_ref().unwrap().children.is_empty());
    }

    #[test]
    fn waited_events() {
        for event in [
            "sleep",
            "game-start",
            "game-end",
            "quit",
            "reboot",
            "shutdown",
        ] {
            assert!(waits_for(event), "{event}");
        }
        for event in [
            "wake",
            "game-select",
            "game-selected",
            "system-select",
            "system-selected",
            "screensaver-start",
            "screensaver-stop",
            "screensaver-game-select",
            "config-changed",
            "settings-changed",
            "controls-changed",
            "theme-changed",
            "start",
            "update-gamelists",
        ] {
            assert!(!waits_for(event), "{event}");
        }
    }

    #[test]
    fn single_scripts_get_the_event_name_first() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let root = format!("{home}/.emulationstation/scripts");
        std::fs::create_dir_all(format!("{root}/quit")).unwrap();
        let out = format!("{home}/out");
        script(
            &format!("{root}/quit/a"),
            &format!("echo \"dir:$#:$1\" >> {out}"),
        );
        script(
            &format!("{root}/b.SH"),
            &format!("echo \"single:$#:$1:$2\" >> {out}"),
        );
        // no Batocera extension: not a single script
        script(&format!("{root}/c"), &format!("echo c >> {out}"));
        // not executable: skipped
        std::fs::write(format!("{root}/d.sh"), "echo d").unwrap();

        assert_eq!(fire_event("quit", &["reboot"]), 0);
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "dir:1:reboot\nsingle:2:quit:reboot\n"
        );

        // every event reaches the single scripts
        std::fs::remove_file(&out).unwrap();
        assert_eq!(fire_event("shutdown", &[]), 0);
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "single:1:shutdown:\n"
        );
    }

    #[test]
    fn script_folders_are_used_once_and_include_the_run_time_folder() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let run = format!("{home}/run/scripts");
        RUN_DIR.with(|d| *d.borrow_mut() = run.clone());
        // the binary in ~/.emulationstation: the same folder as the home's
        let user = format!("{home}/.emulationstation/scripts");
        assert_eq!(
            distinct_roots([user.clone(), user.clone(), run.clone()]),
            [user.clone(), run.clone()]
        );
        assert_eq!(
            distinct_roots([String::new(), user.clone(), String::new()]),
            std::slice::from_ref(&user)
        );
        assert_eq!(script_roots()[1..], [user, run.clone()]);
        assert_eq!(RUN_SCRIPTS_DIR, "/var/run/emulationstation/scripts");

        let user = format!("{home}/.emulationstation/scripts/sleep");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(format!("{run}/sleep")).unwrap();
        let out = format!("{home}/out");
        script(&format!("{user}/z"), &format!("echo user >> {out}"));
        script(&format!("{run}/sleep/a"), &format!("echo run >> {out}"));

        assert_eq!(fire_event("sleep", &[]), 0);
        // ES's folders first, each run once
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "user\nrun\n");
        RUN_DIR.with(|d| d.borrow_mut().clear());
    }

    #[test]
    fn the_listing_follows_the_folders() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let out = format!("{home}/out");

        // no script folder yet: listed (and watched) at the first event
        assert_eq!(fire_event("game-end", &[]), 0);
        assert!(lock().as_ref().unwrap().events.is_empty());

        // a script folder created afterwards is seen at the next event
        let scripts = format!("{home}/.emulationstation/scripts/game-end");
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::write(
            format!("{scripts}/a"),
            format!("#!/bin/sh\necho a >> {out}\n"),
        )
        .unwrap();
        assert_eq!(fire_event("game-end", &[]), 0);
        assert!(!std::path::Path::new(&out).exists(), "not executable yet");

        // made executable
        std::fs::set_permissions(
            format!("{scripts}/a"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert_eq!(fire_event("game-end", &[]), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "a\n");

        // removed
        std::fs::remove_file(format!("{scripts}/a")).unwrap();
        std::fs::remove_file(&out).unwrap();
        assert_eq!(fire_event("game-end", &[]), 0);
        assert!(!std::path::Path::new(&out).exists());
        assert!(lock().as_ref().unwrap().events.is_empty());
    }

    #[test]
    fn identical_selections_run_once() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let root = format!("{home}/.emulationstation/scripts");
        std::fs::create_dir_all(format!("{root}/game-selected")).unwrap();
        std::fs::create_dir_all(format!("{root}/system-selected")).unwrap();
        let out = format!("{home}/out");
        script(
            &format!("{root}/game-selected/a"),
            &format!("echo \"g:$#:$1:$2:$3\" >> {out}"),
        );
        script(
            &format!("{root}/system-selected/a"),
            &format!("echo \"s:$#:$1\" >> {out}"),
        );

        fire_game_selected("snes", "/r/a.sfc", "A");
        assert_eq!(
            wait_for(&out, "g:3:snes:/r/a.sfc:A\n"),
            "g:3:snes:/r/a.sfc:A\n"
        );
        // the same selection again: not run
        fire_game_selected("snes", "/r/a.sfc", "A");
        // another event in between: the selection is announced again
        fire_system_selected("snes");
        let expected = "g:3:snes:/r/a.sfc:A\ns:1:snes\n";
        assert_eq!(wait_for(&out, expected), expected);
        fire_game_selected("snes", "/r/a.sfc", "A");
        let expected = format!("{expected}g:3:snes:/r/a.sfc:A\n");
        assert_eq!(wait_for(&out, &expected), expected);
        assert_eq!(event_key("e", &["a", "", "b", ""]), "e\0a");
    }

    #[test]
    fn events_without_scripts_run_nothing() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        std::fs::create_dir_all(format!("{home}/.emulationstation/scripts/game-start")).unwrap();
        assert_eq!(fire_event("game-select", &["a", "b", "c", "input"]), 0);
        let last = lock().as_ref().unwrap().last_event.clone();
        assert_eq!(fire_event("game-start", &["a"]), 0);
        let scripts = lock();
        let registry = scripts.as_ref().unwrap();
        // the empty folder is not an event with scripts
        assert!(!registry.has_scripts("game-start"));
        assert_eq!(registry.last_event, last);
        // nor are the logs touched
        assert!(!std::path::Path::new(&registry.logs[0]).exists());
    }

    #[test]
    fn a_missing_folder_is_waited_for_on_its_parent() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = home(&dir);
        let run = format!("{home}/var/run/emulationstation/scripts");
        RUN_DIR.with(|d| *d.borrow_mut() = run.clone());
        assert_eq!(fire_event("reboot", &[]), 0);
        {
            let scripts = lock();
            let watcher = scripts.as_ref().unwrap().watcher.as_ref().unwrap();
            assert!(!watcher.changed());
            // an unrelated file in the parent is ignored
            std::fs::write(format!("{home}/other"), "").unwrap();
            assert!(!watcher.changed());
        }
        std::fs::create_dir_all(format!("{run}/reboot")).unwrap();
        let out = format!("{home}/out");
        script(&format!("{run}/reboot/a"), &format!("echo a >> {out}"));
        assert_eq!(fire_event("reboot", &[]), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "a\n");
        RUN_DIR.with(|d| d.borrow_mut().clear());
    }
}
