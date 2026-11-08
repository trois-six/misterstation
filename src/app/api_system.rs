//! Batocera's `ApiSystem` (`es-app/src/ApiSystem.{h,cpp}`), re-implemented
//! from its behavior for a Batocera installation (not in RetroPie ES):
//! the system actions Batocera's menus do through Batocera's own scripts
//! (`batocera-wifi`, `batocera-audio`, `batocera-resolution`,
//! `batocera-config`, `batocera-timezone`, `batocera-services`...).
//!
//! Only the menus of a Batocera installation call these functions
//! (`gui_menu::batocera`); nothing runs elsewhere, and nothing runs until
//! a menu asks (no daemon, no cache, no polling). Like Batocera's ES, the
//! scripts run on the UI thread when the menu opens or saves.
//!
//! The commands go through [`runner`]: `/bin/sh -c` in the program, a
//! recording fake in test builds, which never starts a process (unit
//! tests must not run `batocera-*` or system commands).
//!
//! Batocera bug fixed: Batocera puts user text (Wi-Fi network name and
//! key, time zone, audio device...) between double quotes in its shell
//! commands, so a `"`, `$` or backquote in it broke the command or ran a
//! part of it; the values are quoted for the shell ([`shell_quote`]).

use crate::core::components::system_status;
use crate::core::system_conf;

mod content;
mod disks;
mod hardware;

pub use content::*;
pub use disks::*;
pub use hardware::*;

/// Batocera's `ApiSystem::ScriptId`: the features tied to a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptId {
    Wifi,
    Retroachievements,
    Bluetooth,
    Resolution,
    BiosInformation,
    Netplay,
    Kodi,
    GameSettings,
    Decorations,
    ThemesDownloader,
    TheBezelProject,
    PadsInfo,
    Evmapy,
    BatoceraStore,
    Shaders,
    DiskFormat,
    Overclock,
    PdfExtraction,
    BatoceraPreGamelistsHook,
    Timezones,
    AudioDevice,
    Backup,
    Install,
    Upgrade,
    SupportFile,
    Suspend,
    VersionInfo,
    ReadPlaneMode,
    WritePlaneMode,
    Services,
    Backglass,
    VideoFilters,
    Nfc,
}

/// The programs a feature needs in `/usr/bin` (`isScriptingSupported`'s
/// switch); `None` for the features that are always there.
fn executables(script: ScriptId) -> &'static [&'static str] {
    match script {
        ScriptId::Kodi => &["kodi"],
        ScriptId::Wifi => &["batocera-wifi"],
        ScriptId::Bluetooth => &["batocera-bluetooth"],
        ScriptId::Resolution => &["batocera-resolution"],
        ScriptId::BiosInformation => &["batocera-systems"],
        ScriptId::DiskFormat => &["batocera-format"],
        ScriptId::Overclock => &["batocera-overclock"],
        ScriptId::Netplay => &["7zr"],
        ScriptId::PdfExtraction => &["pdftoppm", "pdfinfo"],
        ScriptId::BatoceraStore => &["batocera-store"],
        ScriptId::TheBezelProject => &["batocera-es-thebezelproject"],
        ScriptId::PadsInfo => &["batocera-padsinfo"],
        ScriptId::Evmapy => &["evmapy"],
        ScriptId::BatoceraPreGamelistsHook => &["batocera-preupdate-gamelists-hook"],
        ScriptId::Timezones => &["batocera-timezone"],
        ScriptId::AudioDevice => &["batocera-audio"],
        ScriptId::Backup => &["batocera-sync"],
        ScriptId::Install => &["batocera-install"],
        ScriptId::SupportFile => &["batocera-support"],
        ScriptId::Upgrade => &["batocera-upgrade"],
        ScriptId::VersionInfo => &["batocera-version"],
        ScriptId::ReadPlaneMode | ScriptId::WritePlaneMode => &["batocera-planemode"],
        ScriptId::Services => &["batocera-services"],
        ScriptId::Backglass => &["batocera-backglass"],
        ScriptId::Nfc => &["batocera-nfc"],
        // THEMESDOWNLOADER, RETROACHIEVEMENTS (no `CHEEVOS_DEV_LOGIN`
        // check: Batocera's build breaks out of the switch) and the
        // features without a script
        ScriptId::ThemesDownloader
        | ScriptId::Retroachievements
        | ScriptId::GameSettings
        | ScriptId::Decorations
        | ScriptId::Shaders
        | ScriptId::VideoFilters
        | ScriptId::Suspend => &[],
    }
}

/// `isScriptingSupported`: every program the feature needs is in
/// `/usr/bin`. SUSPEND: `pm-suspend` and `pm-is-supported` exist and
/// `pm-is-supported --suspend` succeeds.
pub fn is_scripting_supported(script: ScriptId) -> bool {
    if script == ScriptId::Suspend {
        return runner::exists("/usr/sbin/pm-suspend")
            && runner::exists("/usr/bin/pm-is-supported")
            && execute_script("/usr/bin/pm-is-supported --suspend");
    }
    executables(script)
        .iter()
        .all(|exe| runner::exists(&format!("/usr/bin/{exe}")))
}

/// `'value'` for `sh` (see the module documentation).
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// `executeScript(command)`: `system(command)`; whether it exited with 0.
pub fn execute_script(command: &str) -> bool {
    log::info!("Running {command}");
    if runner::system(command) == 0 {
        return true;
    }
    log::error!("Error executing {command}");
    false
}

/// `executeScript(command, func)`: runs `command`, `func` called with each
/// line of its output as it comes; the last line and the exit code.
pub fn execute_script_with(command: &str, func: Option<&dyn Fn(&str)>) -> (String, i32) {
    log::info!("ApiSystem::executeScript -> {command}");
    let mut last = String::new();
    let code = runner::popen_with(command, &mut |line| {
        if let Some(func) = func {
            func(line);
        }
        line.clone_into(&mut last);
    });
    (last, code)
}

/// Runs `command` as Batocera's long scripts do (`updateSystem`,
/// `backupSystem`, `installSystem`): each output line to `func` as it
/// comes and to `log_name` in the log folder (written from scratch), then
/// `Exit code : <code>` when `log_exit_code`; the last line and the exit
/// code.
pub(crate) fn execute_logged_script(
    command: &str,
    log_name: &str,
    log_exit_code: bool,
    func: &dyn Fn(&str),
) -> (String, i32) {
    use std::io::Write;

    let log_path = format!("{}/{log_name}", crate::core::paths::get().log);
    let mut log = std::fs::File::create(&log_path).ok();
    let mut last = String::new();
    let code = runner::popen_with(command, &mut |line| {
        if let Some(log) = &mut log {
            let _ = writeln!(log, "{line}");
        }
        func(line);
        line.clone_into(&mut last);
    });
    if let Some(log) = &mut log
        && log_exit_code
    {
        let _ = writeln!(log, "Exit code : {code}");
    }
    (last, code)
}

/// `executeEnumerationScript(command)`: the lines of `command`'s output.
pub fn execute_enumeration_script(command: &str) -> Vec<String> {
    log::debug!("ApiSystem::executeEnumerationScript -> {command}");
    runner::popen(command).0
}

/// The first line of `command`'s output (Batocera's `popen` + one
/// `fgets`), `None` without output.
fn first_line(command: &str) -> Option<String> {
    runner::popen(command).0.into_iter().next()
}

// ---- version -----------------------------------------------------------------

/// `getVersion(extra)`: `batocera-version [--extra]`'s first line, else
/// (without `--extra`) Batocera's version file; `"none"` for an extra
/// version not found.
pub fn get_version(extra: bool) -> String {
    if is_scripting_supported(ScriptId::VersionInfo) {
        let command = if extra {
            "batocera-version --extra"
        } else {
            "batocera-version"
        };
        if let Some(line) = first_line(command).filter(|l| !l.is_empty()) {
            return line;
        }
    }
    if extra {
        return "none".to_owned();
    }
    std::fs::read_to_string(&crate::core::paths::get().version_info)
        .map(|v| v.replace(['\r', '\n'], ""))
        .unwrap_or_default()
}

// ---- network -----------------------------------------------------------------

/// `ping()`: Google's, Cloudflare's, then Quad9's DNS answers one ping
/// within 2 s.
pub fn ping() -> bool {
    ["8.8.8.8", "1.1.1.1", "9.9.9.9"]
        .iter()
        .any(|ip| execute_script(&format!("ping -c 1 -W 2 -t 255 {ip}")))
}

/// `getIpAddress()`: the first IPv4 address of a network link (else its
/// first non-link-local IPv6 address), `"NOT CONNECTED"` without one.
pub fn get_ip_address() -> String {
    #[cfg(test)]
    if let Some(ip) = runner::fake_ip_address() {
        return ip;
    }
    system_status::query_ip_address().unwrap_or_else(|| NOT_CONNECTED.to_owned())
}

/// What [`get_ip_address`] answers without an address.
pub const NOT_CONNECTED: &str = "NOT CONNECTED";

/// `enableWifi(ssid, key, country)`.
pub fn enable_wifi(ssid: &str, key: &str, country: &str) -> bool {
    execute_script(&format!(
        "batocera-wifi enable {} {} {}",
        shell_quote(ssid),
        shell_quote(key),
        shell_quote(country)
    ))
}

/// `disableWifi()`.
pub fn disable_wifi() -> bool {
    execute_script("batocera-wifi disable")
}

/// `getWifiNetworks(scan)`: the networks around (`scanlist`) or the last
/// scan's (`list`).
pub fn get_wifi_networks(scan: bool) -> Vec<String> {
    execute_enumeration_script(if scan {
        "batocera-wifi scanlist"
    } else {
        "batocera-wifi list"
    })
}

/// `getHostsName()`: `system.hostname`, `127.0.0.1` when unset.
pub fn get_hosts_name() -> String {
    let host_name = system_conf::get("system.hostname");
    if host_name.is_empty() {
        "127.0.0.1".to_owned()
    } else {
        host_name
    }
}

// ---- bluetooth ---------------------------------------------------------------

/// `enableBluetooth()`.
pub fn enable_bluetooth() -> bool {
    execute_script("batocera-bluetooth enable 2>&1 >/dev/null")
}

/// `disableBluetooth()`.
pub fn disable_bluetooth() -> bool {
    execute_script("batocera-bluetooth disable")
}

// ---- video and audio ---------------------------------------------------------

/// `getVideoModes(output)`: `batocera-resolution [--screen <output>]
/// listModes`, lines `<mode>:<name>`.
pub fn get_video_modes(output: &str) -> Vec<String> {
    if output.is_empty() {
        execute_enumeration_script("batocera-resolution listModes")
    } else {
        execute_enumeration_script(&format!(
            "batocera-resolution --screen {} listModes",
            shell_quote(output)
        ))
    }
}

/// `getAvailableVideoOutputDevices()`.
pub fn get_available_video_output_devices() -> Vec<String> {
    execute_enumeration_script("batocera-config lsoutputs")
}

/// `setOverscan(enable)`.
pub fn set_overscan(enable: bool) -> bool {
    execute_script(&format!(
        "batocera-config overscan {}",
        if enable { "enable" } else { "disable" }
    ))
}

/// `getAvailableAudioOutputDevices()`: lines `<device>\t<name>`.
pub fn get_available_audio_output_devices() -> Vec<String> {
    execute_enumeration_script("batocera-audio list")
}

/// `getCurrentAudioOutputDevice()`.
pub fn get_current_audio_output_device() -> String {
    first_line("batocera-audio get").unwrap_or_default()
}

/// `setAudioOutputDevice(selected)` (Batocera then plays its check
/// sound).
pub fn set_audio_output_device(selected: &str) -> bool {
    let ok = runner::system(&format!("batocera-audio set {}", shell_quote(selected))) == 0;
    play_check_sound();
    ok
}

/// `getAvailableAudioOutputProfiles()`.
pub fn get_available_audio_output_profiles() -> Vec<String> {
    execute_enumeration_script("batocera-audio list-profiles")
}

/// `getCurrentAudioOutputProfile()`.
pub fn get_current_audio_output_profile() -> String {
    first_line("batocera-audio get-profile").unwrap_or_default()
}

/// `setAudioOutputProfile(selected)`.
pub fn set_audio_output_profile(selected: &str) -> bool {
    let ok = runner::system(&format!(
        "batocera-audio set-profile {}",
        shell_quote(selected)
    )) == 0;
    play_check_sound();
    ok
}

/// `Sound::get(":/checksound.ogg")->play()`: Batocera's sound, found in
/// its resources on a Batocera installation.
fn play_check_sound() {
    #[cfg(not(test))]
    crate::core::sound::Sound::get(":/checksound.ogg").play();
}

/// `getBrightness`: each `/sys/class/backlight` device with a non-zero
/// `max_brightness`, its brightness in percent.
pub fn get_brightness() -> Vec<BrightnessDevice> {
    get_brightness_in("/sys/class/backlight")
}

/// A backlight (`BrightnessDevice`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrightnessDevice {
    pub path: String,
    pub path_max: String,
    pub value: i32,
}

/// [`get_brightness`] on `root`.
pub fn get_brightness_in(root: &str) -> Vec<BrightnessDevice> {
    let mut files: Vec<String> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    // sort to have a chance to keep always the same values
    files.sort();
    let read_int = |p: &str| {
        std::fs::read_to_string(p)
            .ok()
            .and_then(|t| t.trim().parse::<i64>().ok())
            .unwrap_or(0)
    };
    let mut values = Vec::new();
    for file in files {
        let path = format!("{file}/brightness");
        let path_max = format!("{file}/max_brightness");
        if !std::path::Path::new(&path).exists() || !std::path::Path::new(&path_max).exists() {
            continue;
        }
        let max = read_int(&path_max);
        if max != 0 {
            let value = read_int(&path);
            values.push(BrightnessDevice {
                value: ((value as f32 / max as f32 * 100.0) + 0.5) as i32,
                path,
                path_max,
            });
        }
    }
    values
}

/// `setBrightness(device)`: the percentage written back in the device's
/// steps (at least 1).
pub fn set_brightness(device: &BrightnessDevice) {
    let max = std::fs::read_to_string(&device.path_max)
        .ok()
        .and_then(|t| t.trim().parse::<i64>().ok())
        .unwrap_or(0);
    if max == 0 {
        return;
    }
    let value = ((device.value.clamp(1, 100) as f32 / 100.0 * max as f32) as i64).max(1);
    if let Err(e) = std::fs::write(&device.path, value.to_string()) {
        log::warn!("Cannot set the brightness of {}: {e}", device.path);
    }
}

// ---- system ------------------------------------------------------------------

/// `getAvailableOverclocking()`: lines `<mode> <name...>`.
pub fn get_available_overclocking() -> Vec<String> {
    execute_enumeration_script("batocera-overclock list")
}

/// `setOverclock(mode)`.
pub fn set_overclock(mode: &str) -> bool {
    if mode.is_empty() {
        return false;
    }
    execute_script(&format!("batocera-overclock set {}", shell_quote(mode)))
}

/// `getAvailableStorageDevices()`.
pub fn get_available_storage_devices() -> Vec<String> {
    execute_enumeration_script("batocera-config storage list")
}

/// `getCurrentStorage()`: the first line of `batocera-config storage
/// current`, `INTERNAL` without output.
pub fn get_current_storage() -> String {
    first_line("batocera-config storage current").unwrap_or_else(|| "INTERNAL".to_owned())
}

/// `setStorage(selected)`. The value is one of the script's own lines
/// (`DEV <uuid> <name>`, `INTERNAL`...), passed as its words.
pub fn set_storage(selected: &str) -> bool {
    let words: Vec<String> = selected.split(' ').map(shell_quote).collect();
    execute_script(&format!("batocera-config storage {}", words.join(" ")))
}

/// `getFormatFileSystems()`.
pub fn get_format_file_systems() -> Vec<String> {
    execute_enumeration_script("batocera-format listFstypes")
}

/// `getRootPassword()`: the first line of `batocera-config
/// getRootPassword`.
pub fn get_root_password() -> String {
    first_line("batocera-config getRootPassword").unwrap_or_default()
}

/// `getTimezones()`: the zones of Batocera's time zone folder in its ten
/// continent folders, sorted.
pub fn get_timezones() -> Vec<String> {
    get_timezones_in(&crate::core::paths::get().time_zones)
}

/// [`get_timezones`] in `folder`.
pub fn get_timezones_in(folder: &str) -> Vec<String> {
    const CONTINENTS: [&str; 10] = [
        "Africa",
        "America",
        "Antarctica",
        "Asia",
        "Atlantic",
        "Australia",
        "Etc",
        "Europe",
        "Indian",
        "Pacific",
    ];
    let mut ret = Vec::new();
    let Ok(dir) = std::fs::read_dir(folder) else {
        return ret;
    };
    for continent in dir.flatten() {
        let short_continent = continent.file_name().to_string_lossy().into_owned();
        if !CONTINENTS.contains(&short_continent.as_str()) {
            continue;
        }
        let Ok(zones) = std::fs::read_dir(continent.path()) else {
            continue;
        };
        for file in zones.flatten() {
            if !file.path().is_dir() {
                ret.push(format!(
                    "{short_continent}/{}",
                    file.file_name().to_string_lossy()
                ));
            }
        }
    }
    ret.sort();
    ret.dedup();
    ret
}

/// `getCurrentTimezone()`: `batocera-timezone get`, else `batocera-timezone
/// detect`.
pub fn get_current_timezone() -> String {
    let tz: String = execute_enumeration_script("batocera-timezone get")
        .concat()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !tz.is_empty() {
        return tz;
    }
    execute_enumeration_script("batocera-timezone detect").concat()
}

/// `setTimezone(tz)`.
pub fn set_timezone(tz: &str) -> bool {
    if tz.is_empty() {
        return false;
    }
    execute_script(&format!("batocera-timezone set {}", shell_quote(tz)))
}

/// A service of `batocera-services list` (`Service`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub enabled: bool,
}

/// `getServices()`: the `<name>;<*|->` lines of `batocera-services list`.
pub fn get_services() -> Vec<Service> {
    execute_enumeration_script("batocera-services list")
        .iter()
        .filter_map(|line| {
            let mut parts = line.split(';');
            let (Some(name), Some(state), None) = (parts.next(), parts.next(), parts.next()) else {
                return None;
            };
            Some(Service {
                name: name.to_owned(),
                enabled: state == "*",
            })
        })
        .collect()
}

/// `enableService(name, enable)`: enabled (or disabled) at boot, then
/// started (or stopped).
pub fn enable_service(name: &str, enable: bool) -> bool {
    let name = shell_quote(name);
    execute_script(&format!(
        "batocera-services {} {name}",
        if enable { "enable" } else { "disable" }
    )) && execute_script(&format!(
        "batocera-services {} {name}",
        if enable { "start" } else { "stop" }
    ))
}

/// `generateSupportFile()`.
pub fn generate_support_file() -> bool {
    execute_script("batocera-support")
}

/// `getSystemInformations()`: `batocera-info --full`, lines
/// `<label>: <value>`.
pub fn get_system_informations() -> Vec<String> {
    execute_enumeration_script("batocera-info --full")
}

/// `isPlaneMode()`.
pub fn is_plane_mode() -> bool {
    first_line("batocera-planemode status").is_some_and(|l| l == "on")
}

/// `setPlaneMode(enable)`.
pub fn set_plane_mode(enable: bool) -> bool {
    execute_script(&format!(
        "batocera-planemode {}",
        if enable { "enable" } else { "disable" }
    ))
}

/// `suspend()`.
pub fn suspend() {
    execute_script("/usr/bin/batocera-shutdown gui");
}

/// The `code description` lines of `command` (Batocera's
/// `getScriptOutput`, the keyboard layouts): split at the first space,
/// leading spaces of the description removed, lines without a space
/// skipped.
pub fn get_script_output(command: &str) -> Vec<(String, String)> {
    runner::popen(command)
        .0
        .iter()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            let (code, name) = l.split_once(' ')?;
            Some((code.to_owned(), name.trim_start_matches(' ').to_owned()))
        })
        .collect()
}

/// `batocera-keyboard set <layout> <variant>`.
pub fn set_keyboard(layout: &str, variant: &str) -> bool {
    runner::system(&format!(
        "/usr/bin/batocera-keyboard set {} {}",
        shell_quote(layout),
        shell_quote(variant)
    )) == 0
}

// ---- external programs -------------------------------------------------------

/// `launchFileManager(window)`: the file manager (`filemanagerlauncher`)
/// in place of MiSTerStation, as a game runs (`launchExternalWindow_before
/// / _after`).
pub fn launch_file_manager() -> bool {
    launch_external("filemanagerlauncher") == 0
}

/// Runs `command` with the screen, sound and input released, as a game
/// launch does; its exit code.
fn launch_external(command: &str) -> i32 {
    #[cfg(test)]
    {
        runner::system(command)
    }
    #[cfg(not(test))]
    {
        crate::app::file_data::run_external_window(command)
    }
}

// ---- runner ------------------------------------------------------------------

/// Where the commands run: a shell in the program, a fake in tests.
pub mod runner {
    /// `popen(command)`: its output lines (without their newline) and its
    /// exit code.
    #[cfg(not(test))]
    pub fn popen(command: &str) -> (Vec<String>, i32) {
        let mut lines = Vec::new();
        let code = popen_with(command, &mut |line| lines.push(line.to_owned()));
        (lines, code)
    }

    /// `popen(command)` read line by line: `func` gets each output line
    /// (without its newline) as soon as the command writes it; the exit
    /// code (`-1` when it did not start or did not exit). The read blocks
    /// on the pipe: nothing runs between two lines.
    #[cfg(not(test))]
    pub fn popen_with(command: &str, func: &mut dyn FnMut(&str)) -> i32 {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let mut child = match Command::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .stdout(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                log::error!("Error executing {command}: {e}");
                return -1;
            }
        };
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                func(&String::from_utf8_lossy(&line));
            }
        }
        child.wait().ok().and_then(|s| s.code()).unwrap_or(-1)
    }

    /// `system(command)`: its exit code (`-1` when it did not exit).
    #[cfg(not(test))]
    pub fn system(command: &str) -> i32 {
        let status = crate::core::platform::run_system_command(command);
        if status != -1 && libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else {
            -1
        }
    }

    /// Whether `path` exists.
    #[cfg(not(test))]
    pub fn exists(path: &str) -> bool {
        std::path::Path::new(path).exists()
    }

    #[cfg(test)]
    pub use fake::*;

    /// The commands' fake (test builds): it records the commands and
    /// answers what the test set, never starting a process. Per thread: a
    /// thread that set nothing uses the fake a test [`share`]d (the menus'
    /// background calls), else an empty one.
    #[cfg(test)]
    pub mod fake {
        use std::cell::RefCell;
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex, PoisonError};

        #[derive(Default)]
        struct Fake {
            commands: Vec<String>,
            outputs: HashMap<String, (Vec<String>, i32)>,
            codes: HashMap<String, i32>,
            files: Vec<String>,
            ip: Option<String>,
        }

        type Shared = Arc<Mutex<Fake>>;

        thread_local! {
            /// This thread's fake, once it set something.
            static FAKE: RefCell<Option<Shared>> = const { RefCell::new(None) };
        }

        /// The fake of the threads that set nothing ([`share`]).
        static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

        fn shared() -> std::sync::MutexGuard<'static, Option<Shared>> {
            SHARED.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// This thread's fake, made if needed.
        fn own() -> Shared {
            FAKE.with(|f| {
                f.borrow_mut()
                    .get_or_insert_with(|| Arc::new(Mutex::new(Fake::default())))
                    .clone()
            })
        }

        /// The fake this thread reads: its own, else the shared one, else
        /// an empty one.
        fn current() -> Shared {
            FAKE.with(|f| f.borrow().clone())
                .or_else(|| shared().clone())
                .unwrap_or_default()
        }

        fn with<R>(fake: &Shared, f: impl FnOnce(&mut Fake) -> R) -> R {
            f(&mut fake.lock().unwrap_or_else(PoisonError::into_inner))
        }

        /// Forgets everything set and recorded; this thread's fake is no
        /// longer shared.
        pub fn reset() {
            let old = FAKE.with(|f| f.borrow_mut().take());
            let mut shared = shared();
            if let (Some(old), Some(s)) = (&old, &*shared)
                && Arc::ptr_eq(old, s)
            {
                *shared = None;
            }
            drop(shared);
            own();
        }

        /// The other threads that set nothing use this thread's fake (the
        /// menus' background calls, under the test lock) until [`reset`].
        pub fn share() {
            crate::core::test_lock::assert_held("api_system::runner::share");
            *shared() = Some(own());
        }

        /// `command` prints `lines` and exits with `code`.
        pub fn set_output(command: &str, lines: &[&str], code: i32) {
            with(&own(), |f| {
                f.outputs.insert(
                    command.to_owned(),
                    (lines.iter().map(|l| (*l).to_owned()).collect(), code),
                );
            });
        }

        /// `command` run by `system()` exits with `code` (0 by default).
        pub fn set_code(command: &str, code: i32) {
            with(&own(), |f| {
                f.codes.insert(command.to_owned(), code);
            });
        }

        /// The programs found in `/usr/bin`.
        pub fn set_executables(names: &[&str]) {
            with(&own(), |f| {
                f.files = names.iter().map(|n| format!("/usr/bin/{n}")).collect();
            });
        }

        /// What `getIpAddress` answers.
        pub fn set_ip_address(ip: &str) {
            with(&own(), |f| f.ip = Some(ip.to_owned()));
        }

        pub(crate) fn fake_ip_address() -> Option<String> {
            with(&current(), |f| f.ip.clone())
        }

        /// The commands run since the last call.
        pub fn take_commands() -> Vec<String> {
            with(&current(), |f| std::mem::take(&mut f.commands))
        }

        pub fn popen(command: &str) -> (Vec<String>, i32) {
            with(&current(), |f| {
                f.commands.push(command.to_owned());
                f.outputs.get(command).cloned().unwrap_or((Vec::new(), 127))
            })
        }

        pub fn popen_with(command: &str, func: &mut dyn FnMut(&str)) -> i32 {
            let (lines, code) = popen(command);
            for line in &lines {
                func(line);
            }
            code
        }

        pub fn system(command: &str) -> i32 {
            with(&current(), |f| {
                f.commands.push(command.to_owned());
                f.codes
                    .get(command)
                    .copied()
                    .or_else(|| f.outputs.get(command).map(|o| o.1))
                    .unwrap_or(0)
            })
        }

        pub fn exists(path: &str) -> bool {
            with(&current(), |f| f.files.iter().any(|p| p == path))
        }
    }
}

#[cfg(test)]
mod tests;
