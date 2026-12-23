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

use std::sync::{Arc, Mutex, PoisonError};

use crate::core::components::system_status;
#[cfg(test)]
use crate::core::system_conf;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};
use crate::core::utils::redact;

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
    /// Kept for `isScriptingSupported` parity: Kodi itself is not ported
    /// (not in Batocera 43.1's build, see
    /// `docs/porting/batocera-installation.md`, "Not ported: Kodi").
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
/// `pm-is-supported --suspend` succeeds; in plain ES mode, else systemd's
/// or elogind's suspend ([`es_suspend_command`]).
pub fn is_scripting_supported(script: ScriptId) -> bool {
    if script == ScriptId::Suspend {
        return pm_can_suspend() || (is_plain_es_mode() && es_suspend_command().is_some());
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
    execute_script_logged(command, command)
}

/// [`execute_script`], logged as `logged`: the command with its secrets
/// replaced (Batocera bug fixed: it logs the Wi-Fi key of
/// `batocera-wifi enable` in clear, at the default level).
fn execute_script_logged(command: &str, logged: &str) -> bool {
    log::info!("Running {logged}");
    if runner::system(command) == 0 {
        return true;
    }
    log::error!("Error executing {logged}");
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

/// [`execute_script_with`] in a process group of its own, whose id
/// `on_start` gets (to interrupt it); the exit code.
fn execute_script_streamed(
    command: &str,
    on_start: Option<&mut dyn FnMut(i32)>,
    on_line: &mut dyn FnMut(&str),
) -> i32 {
    log::info!("ApiSystem::executeScript -> {command}");
    runner::popen_stream(command, on_start, on_line)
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

/// `ping()`: Google's, Cloudflare's or Quad9's DNS answers one ping
/// within 2 s.
///
/// Not in Batocera (air-gap rule): the three are asked at once, so the
/// answer takes at most 2 s (Batocera asks them in turn: 6 s without an
/// uplink); each is asked even when another answers.
pub fn ping() -> bool {
    let pings = ["8.8.8.8", "1.1.1.1", "9.9.9.9"]
        .map(|ip| runner::carry(move || execute_script(&format!("ping -c 1 -W 2 -t 255 {ip}"))));
    std::thread::scope(|scope| {
        let running: Vec<_> = pings
            .into_iter()
            .map(|ping| {
                std::thread::Builder::new()
                    .name("ping".to_owned())
                    .spawn_scoped(scope, ping)
            })
            .collect();
        running.into_iter().fold(false, |any, ping| {
            // no thread: no answer
            let answered = ping.is_ok_and(|p| p.join().unwrap_or(false));
            any | answered
        })
    })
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
    let (command, logged) = enable_wifi_command(ssid, key, country);
    execute_script_logged(&command, &logged)
}

/// `batocera-wifi enable 'ssid' 'key' 'country'`, and the same command
/// with the key replaced by [`redact::REDACTED`], as logged.
fn enable_wifi_command(ssid: &str, key: &str, country: &str) -> (String, String) {
    let command = |key: &str| {
        format!(
            "batocera-wifi enable {} {key} {}",
            shell_quote(ssid),
            shell_quote(country)
        )
    };
    (command(&shell_quote(key)), command(redact::REDACTED))
}

/// `disableWifi()`.
pub fn disable_wifi() -> bool {
    execute_script("batocera-wifi disable")
}

/// Whether the installed `batocera-wifi` keeps several networks: it has
/// the commands `configure` and `connect`, which came after 43.1
/// (Batocera's ES is built for the script it ships with and does not ask).
/// The script names its commands in its `case`.
pub(crate) fn wifi_saves_networks() -> bool {
    runner::read("/usr/bin/batocera-wifi").is_some_and(|script| {
        ["\"connected\")", "\"configure\")", "\"connect\")"]
            .iter()
            .all(|command| script.contains(command))
    })
}

/// `configureWifi()`: hands the saved networks to the network manager.
pub(crate) fn configure_wifi() -> bool {
    execute_script("batocera-wifi configure")
}

/// `connectWifi(ssid)`: joins a saved network.
pub(crate) fn connect_wifi(ssid: &str) -> bool {
    execute_script(&format!("batocera-wifi connect {}", shell_quote(ssid)))
}

/// `getConnectedWifiSsid()`: empty when none is.
pub(crate) fn get_connected_wifi_ssid() -> String {
    first_line("batocera-wifi connected").unwrap_or_default()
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
#[cfg(test)]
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

/// The device list of `batocera-bluetooth live_devices` (Batocera's
/// `startBluetoothLiveDevices` / `stopBluetoothLiveDevices`), read on a
/// thread of its own while a pairing screen is open. Dropping it stops
/// the listing ([`LiveDevices::stop`]).
pub struct LiveDevices {
    state: Arc<Mutex<LiveState>>,
}

/// The listing's process group (0 while not started or ended) and
/// whether it was stopped.
#[derive(Default)]
struct LiveState {
    pid: i32,
    stopped: bool,
}

/// `startBluetoothLiveDevices(func)`: `func` gets each line of the
/// listing (`<device id="..." name="..." type="..." status="..." />`), on
/// the listing's thread, until it is stopped.
///
/// The script turns the Bluetooth agent's discovery on and follows its
/// device file with `tail -f`; it ends only when stopped.
pub fn start_bluetooth_live_devices(func: impl FnMut(&str) + Send + 'static) -> LiveDevices {
    let state = Arc::new(Mutex::new(LiveState::default()));
    let shared = state.clone();
    let mut func = func;
    let started = runner::spawn(
        "bt-live-devices",
        runner::carry(move || {
            let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
            // `exec`: the script itself leads the process group, so its
            // interrupt handler runs
            execute_script_streamed(
                "exec batocera-bluetooth live_devices",
                Some(&mut |pid| {
                    let mut s = lock();
                    s.pid = pid;
                    if s.stopped {
                        // stopped before it started
                        runner::interrupt(pid);
                    }
                }),
                &mut |line| func(line),
            );
            lock().pid = 0;
        }),
    );
    if let Err(e) = started {
        // no listing, as when its script cannot run: an empty list, and
        // no discovery to stop
        log::error!("Cannot start the bt-live-devices thread: {e}");
        state.lock().unwrap_or_else(PoisonError::into_inner).stopped = true;
    }
    LiveDevices { state }
}

impl LiveDevices {
    /// `stopBluetoothLiveDevices()`: `batocera-bluetooth
    /// stop_live_devices`, as Batocera runs it when its pairing screen
    /// closes. Once.
    ///
    /// Batocera bug fixed: that command only ends the script's `tail`, so
    /// the script exits without telling the Bluetooth agent to end its
    /// discovery, which went on after the screen closed. The listing is
    /// interrupted first (`SIGINT` to its process group): the script's own
    /// interrupt handler ends the discovery and removes its files, as when
    /// it is stopped from a terminal.
    pub fn stop(&self) {
        let pid = {
            let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if s.stopped {
                return;
            }
            s.stopped = true;
            s.pid
        };
        runner::interrupt(pid);
        execute_script("batocera-bluetooth stop_live_devices");
    }
}

impl Drop for LiveDevices {
    fn drop(&mut self) {
        self.stop();
    }
}

/// `pairBluetoothDevice(deviceName)`: `batocera-bluetooth trust <mac>`
/// (the script waits up to 60 s for the device to be paired).
pub fn pair_bluetooth_device(mac: &str) -> bool {
    execute_script(&format!("batocera-bluetooth trust {}", shell_quote(mac)))
}

/// `connectBluetoothDevice(deviceName)`.
pub fn connect_bluetooth_device(mac: &str) -> bool {
    execute_script(&format!("batocera-bluetooth connect {}", shell_quote(mac)))
}

/// `disconnectBluetoothDevice(deviceName)`.
pub fn disconnect_bluetooth_device(mac: &str) -> bool {
    execute_script(&format!(
        "batocera-bluetooth disconnect {}",
        shell_quote(mac)
    ))
}

/// `removeBluetoothDevice(deviceName)`.
pub fn remove_bluetooth_device(mac: &str) -> bool {
    execute_script(&format!("batocera-bluetooth remove {}", shell_quote(mac)))
}

/// `scanNewBluetooth(func)`: `batocera-bluetooth trust input`, which pairs
/// the pads found within 60 s; `func` gets its status lines as they come.
/// Whether it exited with 0.
pub fn scan_new_bluetooth(func: &dyn Fn(&str)) -> bool {
    execute_script_with("batocera-bluetooth trust input", Some(func)).1 == 0
}

/// `getPairedBluetoothDeviceList()`: the lines of `batocera-bluetooth
/// list` (`<device id="..." name="..." type="..." connected="yes|no" />`).
pub fn get_paired_bluetooth_device_list() -> Vec<String> {
    execute_enumeration_script("batocera-bluetooth list")
}

/// `forgetBluetoothControllers()`.
pub fn forget_bluetooth_controllers() -> bool {
    execute_script("batocera-config forgetBT")
}

/// `Utils::String::extractString(s, "<attr>=\"", "\"", false)`: the value
/// of `attr` in a device line, empty without one.
pub fn extract_attribute(line: &str, attr: &str) -> String {
    let start = format!("{attr}=\"");
    let Some(i) = line.find(&start) else {
        return String::new();
    };
    let rest = &line[i + start.len()..];
    rest.find('"')
        .map_or_else(String::new, |j| rest[..j].to_owned())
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

/// `getBatteryChargeModes()` (upstream c3743ce9): the charge modes
/// `batocera-battery-charge list` offers (`fast`, `standard`,
/// `longlife`); none without the script or a battery that has them.
#[must_use]
pub fn get_battery_charge_modes() -> Vec<String> {
    execute_enumeration_script("batocera-battery-charge list")
}

/// `setBatteryChargeMode(mode)` (upstream c3743ce9).
pub fn set_battery_charge_mode(mode: &str) {
    execute_script(&format!(
        "batocera-battery-charge set {}",
        shell_quote(mode)
    ));
}

/// `getGpus()` (upstream 93fd6a49): `batocera-resolution listGpus`'s
/// lines, `<id> <name...>`.
#[must_use]
pub fn get_gpus() -> Vec<String> {
    execute_enumeration_script("batocera-resolution listGpus")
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
    #[cfg(test)]
    {
        get_brightness_in(&TEST_BACKLIGHT_ROOT.with(|r| r.borrow().clone()))
    }
    #[cfg(not(test))]
    {
        get_brightness_in("/sys/class/backlight")
    }
}

/// A backlight (`BrightnessDevice`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrightnessDevice {
    pub path: String,
    pub path_max: String,
    pub value: i32,
}

/// Whether a backlight can be controlled ([`get_brightness`] finds one):
/// looked up once per run, the first time a menu asks (backlights do not
/// come and go while the frontend runs); in test builds, every time.
#[must_use]
pub fn has_backlight() -> bool {
    #[cfg(test)]
    {
        !get_brightness_in(&TEST_BACKLIGHT_ROOT.with(|r| r.borrow().clone())).is_empty()
    }
    #[cfg(not(test))]
    {
        thread_local! {
            static FOUND: std::cell::OnceCell<bool> = const { std::cell::OnceCell::new() };
        }
        FOUND.with(|f| *f.get_or_init(|| !get_brightness().is_empty()))
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the folder [`has_backlight`] reads (none by default).
    static TEST_BACKLIGHT_ROOT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Tests: [`has_backlight`] and [`get_brightness`] read `root`.
#[cfg(test)]
pub fn set_backlight_root_for_test(root: &str) {
    TEST_BACKLIGHT_ROOT.with(|r| root.clone_into(&mut r.borrow_mut()));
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

/// `suspend()`: Batocera's `batocera-shutdown gui`. In plain ES mode,
/// systemd's or elogind's suspend ([`es_suspend_command`]), else
/// `pm-suspend` (ES bug fixed: the earlier port ran Batocera's script,
/// missing there, so the "suspend" screensaver did nothing).
pub fn suspend() {
    if is_plain_es_mode() {
        execute_script(es_suspend_command().unwrap_or("/usr/sbin/pm-suspend"));
        return;
    }
    execute_script("/usr/bin/batocera-shutdown gui");
}

/// Plain ES mode: neither a Batocera installation nor a MiSTer (a RetroPie
/// or generic Linux desktop).
#[must_use]
pub fn is_plain_es_mode() -> bool {
    !crate::core::installation::is_batocera() && !crate::app::mister::framebuffer::is_mister()
}

/// Batocera's SUSPEND test: `pm-suspend` and `pm-is-supported` exist and
/// `pm-is-supported --suspend` succeeds.
fn pm_can_suspend() -> bool {
    runner::exists("/usr/sbin/pm-suspend")
        && runner::exists("/usr/bin/pm-is-supported")
        && execute_script("/usr/bin/pm-is-supported --suspend")
}

/// logind's question whether this session may suspend (`CanSuspend`).
pub const LOGIND_CAN_SUSPEND: &str = "busctl call org.freedesktop.login1 /org/freedesktop/login1 \
                                      org.freedesktop.login1.Manager CanSuspend";

/// Plain ES mode: the command that suspends the system, `None` when it
/// cannot. Found once per run, the first time a menu asks (no polling):
/// the kernel can sleep (`mem`, `standby` or `freeze` in
/// `/sys/power/state`, logind's own test), a suspend tool (`systemctl
/// suspend` under a running systemd, else elogind's `loginctl suspend`),
/// and, when `busctl` can ask logind, its `CanSuspend` answer is `yes`
/// (not `challenge`: no password prompt exists in the frontend).
#[must_use]
pub fn es_suspend_command() -> Option<&'static str> {
    #[cfg(test)]
    {
        find_es_suspend_command(&TEST_POWER_STATE.with(|p| p.borrow().clone()))
    }
    #[cfg(not(test))]
    {
        thread_local! {
            static FOUND: std::cell::OnceCell<Option<&'static str>> =
                const { std::cell::OnceCell::new() };
        }
        FOUND.with(|f| {
            *f.get_or_init(|| {
                find_es_suspend_command(
                    &std::fs::read_to_string("/sys/power/state").unwrap_or_default(),
                )
            })
        })
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the text of `/sys/power/state`.
    static TEST_POWER_STATE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Tests: what `/sys/power/state` lists.
#[cfg(test)]
pub fn set_power_state_for_test(states: &str) {
    TEST_POWER_STATE.with(|p| states.clone_into(&mut p.borrow_mut()));
}

/// [`es_suspend_command`] with `power_states`, the text of
/// `/sys/power/state`.
fn find_es_suspend_command(power_states: &str) -> Option<&'static str> {
    if !power_states
        .split_ascii_whitespace()
        .any(|s| matches!(s, "mem" | "standby" | "freeze"))
    {
        return None;
    }
    let found = |name: &str| {
        runner::exists(&format!("/usr/bin/{name}")) || runner::exists(&format!("/bin/{name}"))
    };
    let command = if runner::exists("/run/systemd/system") && found("systemctl") {
        "systemctl suspend"
    } else if found("loginctl") {
        "loginctl suspend"
    } else {
        return None;
    };
    if found("busctl") {
        let (lines, code) = runner::popen(LOGIND_CAN_SUSPEND);
        if code != 0 || lines.first().map(|l| l.trim()) != Some("s \"yes\"") {
            log::info!("Suspend is not allowed by logind");
            return None;
        }
    }
    Some(command)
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

// ---- hotkeys and keyboard-to-pads --------------------------------------------

/// A joystick hotkey of `batocera-joysticks-hotkeys` (`Hotkey`): HOTKEY +
/// `button` does `action` (`""`: nothing), `default_action` without the
/// user's file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hotkey {
    pub button: String,
    pub action: String,
    pub default_action: String,
}

/// A global hotkey of `batocera-hotkeys` (`GlobalHotkey`): `key` of the
/// device whose configuration is `device_config` does `action`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalHotkey {
    pub device_fancy_name: String,
    pub device_config: String,
    pub key: String,
    pub action: String,
}

/// A trackball or spinner `batocera-trackballs-spinners` knows
/// (`TrackballSpinner`, upstream aa9c7d8b): `kind` is `trackball` or
/// `spinner`, `source` `user` for one the user declared.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackballSpinner {
    pub name: String,
    pub kind: String,
    pub source: String,
    pub key: String,
}

/// A keyboard turned into pads by `keyboardToPads` (`Keyboardtopad`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keyboardtopad {
    pub name: String,
    pub config: String,
    pub device_path: String,
}

/// A key of a keyboard-to-pads device (`KeyboardtopadKey`): the keyboard
/// key `name` gives the pad input `value` (`btn:south`...).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardtopadKey {
    pub name: String,
    pub value: String,
}

/// A pad (`joystick`) or the hotkeys device (`hotkeys`) a keyboard-to-pads
/// configuration makes (`KeyboardtopadDevice`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardtopadDevice {
    pub name: String,
    pub type_: String,
    pub keys: Vec<KeyboardtopadKey>,
}

/// The XML a script printed (its lines joined with `\n`), parsed; `None`
/// (logged as Batocera does) when empty or not XML.
fn script_xml(command: &str, what: &str) -> Option<XmlDocument> {
    let data = execute_enumeration_script(command).join("\n");
    if data.is_empty() {
        log::error!("List is empty");
        return None;
    }
    let mut doc = XmlDocument::new();
    if !doc.load_string(&data).ok() {
        log::error!("Unable to parse {what}");
        return None;
    }
    Some(doc)
}

/// The `<root>` element of `doc` (logged when missing).
fn xml_root<'a>(doc: &'a XmlDocument, root: &str) -> Option<XmlNode<'a>> {
    let node = doc.child(root);
    if node.is_none() {
        log::error!("Could not find <{root}> node");
    }
    node
}

/// An attribute's value, empty without it.
fn attr(node: XmlNode<'_>, name: &str) -> String {
    node.attribute(name)
        .map_or_else(String::new, |a| a.value().to_owned())
}

/// `getJoysticksHotkeys()`: `batocera-joysticks-hotkeys`'s `<hotkeys>`
/// (player 1's HOTKEY + button actions, from the user's
/// `/userdata/system/configs/hotkeys.keys` or Batocera's).
pub fn get_joysticks_hotkeys() -> Vec<Hotkey> {
    log::debug!("ApiSystem::getJoysticksHotkeys");
    let Some(doc) = script_xml("batocera-joysticks-hotkeys", "hotkeys") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "hotkeys") else {
        return Vec::new();
    };
    root.children_named("hotkey")
        .map(|h| Hotkey {
            button: attr(h, "button"),
            action: attr(h, "action"),
            default_action: attr(h, "default"),
        })
        .collect()
}

/// `getJoysticksHotkeysValues()`: the actions a hotkey can do, one per
/// line.
pub fn get_joysticks_hotkeys_values() -> Vec<String> {
    execute_enumeration_script("batocera-joysticks-hotkeys --values")
}

/// `setJoysticksHotkeys(hotkeys)`: `batocera-joysticks-hotkeys --<button>
/// <action>...` (`default` and `none` as the script takes them).
pub fn set_joysticks_hotkeys(hotkeys: &[Hotkey]) {
    log::debug!("ApiSystem::setJoysticksHotkeys");
    // Batocera bug fixed: the button (from `hotkeys.keys`, through the
    // script's XML) went into the command as is; a button that is not a
    // plain name is left out
    let button_name = |b: &str| {
        b.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    };
    let params: String = hotkeys
        .iter()
        .filter(|h| {
            let plain = button_name(&h.button);
            if !plain {
                log::warn!("Ignoring the hotkey button {:?}", h.button);
            }
            plain
        })
        .map(|h| format!(" --{} {}", h.button, shell_quote(&h.action)))
        .collect();
    execute_script(&format!("batocera-joysticks-hotkeys {params}"));
}

/// `getGlobalHotkeysValues()`: the `name`s of `batocera-hotkeys
/// --values`'s `<mapping>`.
pub fn get_global_hotkeys_values() -> Vec<String> {
    log::debug!("ApiSystem::getGlobalHotkeysValues");
    let Some(doc) = script_xml("batocera-hotkeys --values", "hotkeys values") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "mapping") else {
        return Vec::new();
    };
    root.children_named("key")
        .filter_map(|k| k.attribute("name").map(|a| a.value().to_owned()))
        .collect()
}

/// `detectGlobalHotkeys()`: the keys pressed twice within 4 s
/// (`batocera-hotkeys --detect`).
pub fn detect_global_hotkeys() -> Vec<GlobalHotkey> {
    log::debug!("ApiSystem::detectGlobalHotkey");
    let Some(doc) = script_xml("batocera-hotkeys --detect", "hotkeys") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "keys") else {
        return Vec::new();
    };
    root.children_named("key")
        .map(|k| GlobalHotkey {
            key: attr(k, "key"),
            device_config: attr(k, "config"),
            ..GlobalHotkey::default()
        })
        .collect()
}

/// `getGlobalHotkeys()`: `batocera-hotkeys`'s hotkeys of the connected
/// devices and the user's, device by device.
pub fn get_global_hotkeys() -> Vec<GlobalHotkey> {
    log::debug!("ApiSystem::getGlobalHotkeys");
    let Some(doc) = script_xml("batocera-hotkeys", "hotkeys") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "hotkeys") else {
        return Vec::new();
    };
    let mut hotkeys = Vec::new();
    for device in root.children_named("device") {
        for hotkey in device.children_named("hotkey") {
            hotkeys.push(GlobalHotkey {
                device_fancy_name: attr(device, "fancy_name"),
                device_config: attr(device, "config"),
                key: attr(hotkey, "key"),
                action: attr(hotkey, "action"),
            });
        }
    }
    hotkeys
}

/// `setGlobalHotkey(config, key, action)`.
pub fn set_global_hotkey(config: &str, key: &str, action: &str) {
    log::debug!("ApiSystem::setGlobalHotkey");
    execute_script(&format!(
        "batocera-hotkeys --set --config {} --key {} --action {}",
        shell_quote(config),
        shell_quote(key),
        shell_quote(action)
    ));
}

/// `removeGlobalHotkey(config, key)`.
pub fn remove_global_hotkey(config: &str, key: &str) {
    log::debug!("ApiSystem::removeGlobalHotkey");
    execute_script(&format!(
        "batocera-hotkeys --remove --config {} --key {}",
        shell_quote(config),
        shell_quote(key)
    ));
}

/// `detectTrackballSpinners(type)` (upstream aa9c7d8b): the device of
/// `kind` (`trackball` or `spinner`) moved during the next 8 s is
/// declared. Blocks those seconds: call it off the UI thread.
pub fn detect_trackball_spinners(kind: &str) {
    log::debug!("ApiSystem::detectTrackballSpinners");
    match kind {
        "trackball" => {
            execute_script("batocera-trackballs-spinners --detect-trackball --save-detection");
        }
        "spinner" => {
            execute_script("batocera-trackballs-spinners --detect-spinner --save-detection");
        }
        _ => {}
    }
}

/// `getTrackballSpinners()` (upstream aa9c7d8b): the trackballs and
/// spinners `batocera-trackballs-spinners --list --xml` knows.
#[must_use]
pub fn get_trackball_spinners() -> Vec<TrackballSpinner> {
    log::debug!("ApiSystem::getTrackballSpinners");
    let Some(doc) = script_xml(
        "batocera-trackballs-spinners --list --xml",
        "trackballspinners",
    ) else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "trackballspinners") else {
        return Vec::new();
    };
    root.children_named("trackballspinner")
        .map(|d| TrackballSpinner {
            name: attr(d, "name"),
            kind: attr(d, "type"),
            source: attr(d, "source"),
            key: attr(d, "key"),
        })
        .collect()
}

/// `removeTrackballSpinners(key)` (upstream aa9c7d8b): forgets a device
/// the user declared.
pub fn remove_trackball_spinners(key: &str) {
    log::debug!("ApiSystem::removeTrackballSpinners");
    execute_script(&format!(
        "batocera-trackballs-spinners --unregister {}",
        shell_quote(key)
    ));
}

/// `getKeyboardtopads()`: the keyboards `keyboardToPads --search` finds
/// (udev's `ID_INPUT_KEYBOARDTOPADS`: JammaSD, I-PAC...).
pub fn get_keyboardtopads() -> Vec<Keyboardtopad> {
    log::debug!("ApiSystem::getKeyboardtopads");
    let Some(doc) = script_xml("keyboardToPads --search", "keyboardtopads") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "keyboardtopads") else {
        return Vec::new();
    };
    root.children_named("device")
        .map(|d| Keyboardtopad {
            name: attr(d, "name"),
            config: attr(d, "config"),
            device_path: attr(d, "device"),
        })
        .collect()
}

/// `getKeyboardtopadDevices(config)`: the devices of a keyboard-to-pads
/// configuration (`keyboardToPads --config <config> --get-config`).
pub fn get_keyboardtopad_devices(config: &str) -> Vec<KeyboardtopadDevice> {
    log::debug!("ApiSystem::getKeyboardtopadDevices");
    let command = format!(
        "keyboardToPads --config {} --get-config",
        shell_quote(config)
    );
    let Some(doc) = script_xml(&command, "getKeyboardtopadDevices") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "keyboardtopad") else {
        return Vec::new();
    };
    root.children_named("device")
        .map(|d| KeyboardtopadDevice {
            name: attr(d, "name"),
            type_: attr(d, "type"),
            keys: d
                .children_named("key")
                .map(|k| KeyboardtopadKey {
                    name: attr(k, "name"),
                    value: attr(k, "value"),
                })
                .collect(),
        })
        .collect()
}

/// `getKeyboardtopadKeyValues()`: the hotkey actions and their event codes
/// (`batocera-hotkeys --values`: `name`, `evcode`).
pub fn get_keyboardtopad_key_values() -> Vec<KeyboardtopadKey> {
    log::debug!("ApiSystem::getKeyboardtopadValues");
    let Some(doc) = script_xml("batocera-hotkeys --values", "hotkeys values") else {
        return Vec::new();
    };
    let Some(root) = xml_root(&doc, "mapping") else {
        return Vec::new();
    };
    root.children_named("key")
        .map(|k| KeyboardtopadKey {
            name: attr(k, "name"),
            value: attr(k, "evcode"),
        })
        .collect()
}

/// `saveKeyboardtopads(ktp, devices)`: one `keyboardToPads --set` per
/// device. The pads after the first one without a name or keys are
/// removed (`--device-keep`), the others are numbered by type.
pub fn save_keyboardtopads(ktp: &Keyboardtopad, devices: &[KeyboardtopadDevice]) {
    log::debug!("ApiSystem::saveKeyboardtopads");
    let cmd = format!("keyboardToPads --set --config {}", shell_quote(&ktp.config));

    let mut njoys = 0;
    let mut nhotkeys = 0;
    let mut stopjoy = false;

    for (d, dev) in devices.iter().enumerate() {
        let mut enabled = (!dev.name.is_empty() || dev.type_ != "joystick") && !dev.keys.is_empty();

        // don't continue on joysticks if one is disabled
        if dev.type_ == "joystick" && !enabled && !stopjoy {
            stopjoy = true;
            execute_script(&format!(
                "{cmd} --device-type {} --device-keep {d}",
                shell_quote(&dev.type_)
            ));
        }
        if dev.type_ == "joystick" && enabled && stopjoy {
            enabled = false;
        }

        if enabled {
            let ndev = match dev.type_.as_str() {
                "joystick" => njoys,
                "hotkeys" => nhotkeys,
                _ => 0,
            };
            let values: Vec<String> = dev
                .keys
                .iter()
                .map(|k| format!("{}={}", k.value, k.name))
                .collect();
            execute_script(&format!(
                "{cmd} --device-number {ndev} --device-name {} --device-type {} --set-values {}",
                shell_quote(&dev.name),
                shell_quote(&dev.type_),
                shell_quote(&values.join(","))
            ));
        }
        match dev.type_.as_str() {
            "joystick" => njoys += 1,
            "hotkeys" => nhotkeys += 1,
            _ => {}
        }
    }
}

/// `detectEvKey(devicePath)`: the first key pressed on the device within
/// 4 s, in evdev form (`key:a`), empty without one.
pub fn detect_ev_key(device_path: &str) -> String {
    log::debug!("ApiSystem::detectEvKey");
    let command = format!(
        "batocera-hotkeys --detect --count 1 --nowait --evformat --device {}",
        shell_quote(device_path)
    );
    let Some(doc) = script_xml(&command, "hotkeys") else {
        return String::new();
    };
    let Some(root) = xml_root(&doc, "keys") else {
        return String::new();
    };
    root.children_named("key")
        .filter_map(|k| k.attribute("key").map(|a| a.value().to_owned()))
        .last()
        .unwrap_or_default()
}

// ---- NFC ---------------------------------------------------------------------

/// The file `batocera-nfc` creates while its reader is ready.
pub const NFC_RUNNING: &str = "/var/run/batocera-nfc.running";

/// `isScriptingSupported(NFC) && nfc_is_available()`: `batocera-nfc` is
/// installed and its service has a reader ready (the `simple_nfc` service
/// of BATOCERA SERVICES runs it). Two `stat`s when the game menu opens.
pub fn nfc_is_available() -> bool {
    is_scripting_supported(ScriptId::Nfc) && runner::exists(NFC_RUNNING)
}

/// `nfc_write(game)`: `batocera-nfc --write <path>`, which waits up to
/// 30 s for a tag on the reader and writes the path to it; whether it
/// did. The service's own on-connect scripts launch the game when the
/// tag is read later.
pub fn nfc_write(game: &str) -> bool {
    // Batocera bug fixed: the path went between double quotes, so `$()`,
    // backquotes or a `"` in a game's file name ran or broke the command
    execute_script(&format!("batocera-nfc --write {}", shell_quote(game)))
}

// ---- external programs -------------------------------------------------------

/// `launchControlcenter()`: Batocera's control center, waited for.
pub fn launch_controlcenter() {
    runner::system("batocera-controlcenter");
}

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
        popen_stream(command, None, func)
    }

    /// [`popen_with`]; with `on_start`, the command runs in a process
    /// group of its own, whose id `on_start` gets once it is started (for
    /// [`interrupt`]).
    #[cfg(not(test))]
    pub fn popen_stream(
        command: &str,
        on_start: Option<&mut dyn FnMut(i32)>,
        on_line: &mut dyn FnMut(&str),
    ) -> i32 {
        use std::io::{BufRead, BufReader};
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};

        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(command).stdout(Stdio::piped());
        if on_start.is_some() {
            cmd.process_group(0);
        }
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                log::error!("Error executing {command}: {e}");
                return -1;
            }
        };
        if let Some(on_start) = on_start {
            on_start(child.id() as i32);
        }
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                on_line(&String::from_utf8_lossy(&line));
            }
        }
        child.wait().ok().and_then(|s| s.code()).unwrap_or(-1)
    }

    /// Sends `SIGINT` to the process group `pid` started by
    /// [`popen_stream`] (nothing for 0).
    #[cfg(not(test))]
    pub fn interrupt(pid: i32) {
        if pid > 0 {
            // the process group of a command we started
            let _ = crate::core::sys::process::kill(-pid, libc::SIGINT);
        }
    }

    /// Runs `job` on a thread of its own (Batocera's `std::thread` of the
    /// scans); in test builds, at once on this thread, where the
    /// commands' fake lives. A thread that cannot start drops `job`
    /// unrun and is the error (Batocera's `std::thread` throws, which
    /// ends the program).
    #[cfg(not(test))]
    pub fn spawn(name: &str, job: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(job)
            .map(|_| ())
    }

    /// `job` made to run on another thread with this thread's commands
    /// (the fake's state in test builds; `job` itself in the program).
    #[cfg(not(test))]
    pub fn carry<R>(
        job: impl FnOnce() -> R + Send + 'static,
    ) -> impl FnOnce() -> R + Send + 'static {
        job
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

    /// The text of the file `path` (a script), if it can be read.
    #[cfg(not(test))]
    pub(crate) fn read(path: &str) -> Option<String> {
        let text = std::fs::read(path).ok()?;
        Some(String::from_utf8_lossy(&text).into_owned())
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
            texts: HashMap<String, String>,
            ip: Option<String>,
            spawn_fails: bool,
        }

        type Shared = Arc<Mutex<Fake>>;

        /// The process group id the fake gives a command run in its own.
        pub const FAKE_PID: i32 = 4242;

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

        /// Other files found (after [`set_executables`], which replaces
        /// the list).
        pub fn add_files(paths: &[&str]) {
            with(&own(), |f| {
                f.files.extend(paths.iter().map(|p| (*p).to_owned()));
            });
        }

        /// The file `path` holds `text`.
        pub fn set_text(path: &str, text: &str) {
            with(&own(), |f| f.texts.insert(path.to_owned(), text.to_owned()));
        }

        pub(crate) fn read(path: &str) -> Option<String> {
            with(&current(), |f| f.texts.get(path).cloned())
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
            popen_stream(command, None, func)
        }

        pub fn popen_stream(
            command: &str,
            on_start: Option<&mut dyn FnMut(i32)>,
            on_line: &mut dyn FnMut(&str),
        ) -> i32 {
            let (lines, code) = popen(command);
            if let Some(on_start) = on_start {
                // the fake's "process group"
                on_start(FAKE_PID);
            }
            for line in &lines {
                on_line(line);
            }
            code
        }

        /// Records `kill -INT -<pid>`.
        pub fn interrupt(pid: i32) {
            if pid > 0 {
                with(&current(), |f| f.commands.push(format!("kill -INT -{pid}")));
            }
        }

        /// Runs `job` at once (see the program's `spawn`), or drops it
        /// unrun after [`set_spawn_failure`].
        pub fn spawn(_name: &str, job: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
            if with(&current(), |f| f.spawn_fails) {
                drop(job);
                return Err(std::io::Error::other("no thread"));
            }
            job();
            Ok(())
        }

        /// The threads [`spawn`] starts fail to start.
        pub fn set_spawn_failure(fails: bool) {
            with(&own(), |f| f.spawn_fails = fails);
        }

        /// `job` with this thread's fake used by the thread running it.
        pub fn carry<R>(
            job: impl FnOnce() -> R + Send + 'static,
        ) -> impl FnOnce() -> R + Send + 'static {
            let fake = current();
            move || {
                FAKE.with(|f| *f.borrow_mut() = Some(fake));
                job()
            }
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
