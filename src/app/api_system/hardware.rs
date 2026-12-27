//! Batocera's `ApiSystem` for the LED hardware (the `/sys/class/leds`
//! devices of handhelds and joystick rings) and the backglass screen
//! (`batocera-backglass`).
//!
//! The LED type and paths are looked for once, at the first question, and
//! kept (Batocera's `mSystemLedType`, `LED_COLOUR_NAME`,
//! `LED_BRIGHTNESS_VALUE`); nothing is read before SYSTEM SETTINGS opens.
//! Upstream after 703116c6 (898d007d and what it builds on): `led.mode`,
//! the battery levels, the handhelds whose LEDs only
//! `batocera-led-handheld` drives, the single-colour LEDs and the channel
//! order of `multi_index`.
//!
//! Batocera bug fixed: a colour file or `led.colour` value that is not
//! three numbers threw from `std::stoi` and ended Batocera's ES; such a
//! value reads as 0 here.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{execute_enumeration_script, execute_script};
use crate::core::{math, system_conf};

/// `mSystemLedType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LedType {
    None,
    /// One `multi_intensity` file for the colour.
    Unified,
    /// One `brightness` file per channel (`l:r1`, `l:g1`, `l:b1`...).
    Addressable,
    /// Driven by `batocera-led-handheld` (Anbernic `CubeXX` and RG Vita Pro,
    /// Lenovo Legion Go and Go S).
    Script,
    /// The same, with a brightness command (Anbernic RG 55G1).
    ScriptWithBrightness,
    /// On or off (Ayn Odin).
    Monochrome,
}

/// The single-colour LEDs.
const MONOCHROME_NODES: [&str; 4] = ["left_joystick", "right_joystick", "left_side", "right_side"];

/// The RG 55G1's stick LEDs, behind the joypad's driver.
const RG55G1_LEDS: &str = if cfg!(test) {
    "/nonexistent/led_set"
} else {
    "/sys/devices/platform/singleadc-joypad/led_set"
};

/// The `led.mode` values drawn by the LED daemon, not from `led.colour`.
fn is_led_effect(mode: &str) -> bool {
    matches!(mode, "rainbow" | "chroma" | "pulse" | "battery")
}

struct Leds {
    root: String,
    kind: LedType,
    /// `LED_COLOUR_NAME`: the `multi_intensity` file of a unified LED.
    colour_name: String,
    /// `LED_BRIGHTNESS_VALUE` / `LED_MAX_BRIGHTNESS_VALUE`.
    brightness: String,
    max_brightness: String,
    /// The addressable channels' files, found at the first colour change.
    channels: Option<[Vec<String>; 3]>,
}

/// Where the LEDs are; none in test builds unless a test sets a folder
/// (tests never depend on the machine).
const LEDS_ROOT: &str = if cfg!(test) {
    "/nonexistent/leds"
} else {
    "/sys/class/leds"
};

static LEDS: Mutex<Leds> = Mutex::new(Leds {
    root: String::new(),
    kind: LedType::None,
    colour_name: String::new(),
    brightness: String::new(),
    max_brightness: String::new(),
    channels: None,
});

fn leds() -> MutexGuard<'static, Leds> {
    let mut l = LEDS.lock().unwrap_or_else(PoisonError::into_inner);
    if l.root.is_empty() {
        l.root = LEDS_ROOT.to_owned();
    }
    l
}

/// Tests: the LEDs are looked for again, under `root`.
#[cfg(test)]
pub(crate) fn reset_leds_for_test(root: &str) {
    crate::core::test_lock::assert_held("api_system::reset_leds_for_test");
    let mut l = LEDS.lock().unwrap_or_else(PoisonError::into_inner);
    *l = Leds {
        root: root.to_owned(),
        kind: LedType::None,
        colour_name: String::new(),
        brightness: String::new(),
        max_brightness: String::new(),
        channels: None,
    };
}

/// `std::stoi`: the leading number of `s` (spaces skipped), 0 without one
/// (see the module documentation).
fn stoi(s: &str) -> i32 {
    let s = s.trim_start();
    let end = s
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+'))))
        .map_or(s.len(), |(i, _)| i);
    s[..end].parse().unwrap_or(0)
}

/// The entries of `root` (`getDirContent`), sorted.
fn dir_content(root: &str) -> Vec<String> {
    let mut entries: Vec<String> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    entries
}

fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

fn read_text(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn write_text(path: &str, text: &str) {
    if let Err(e) = std::fs::write(path, text) {
        log::warn!("Cannot write {path}: {e}");
    }
}

/// `"R G B"`, the default colour when empty.
fn colour_from_conf(default: &str) -> String {
    let colour = system_conf::get("led.colour");
    if colour.is_empty() {
        default.to_owned()
    } else {
        colour
    }
}

/// Three numbers separated by spaces (`std::getline(ss, token, ' ')`).
fn parse_three(text: &str) -> (i32, i32, i32) {
    let mut parts = text.splitn(3, ' ');
    let a = stoi(parts.next().unwrap_or(""));
    let b = stoi(parts.next().unwrap_or(""));
    let c = stoi(parts.next().unwrap_or(""));
    (a, b, c)
}

/// `getLEDColours`: `led.colour` (`255 0 165` when unset).
pub fn get_led_colours() -> (i32, i32, i32) {
    let colours = parse_three(&colour_from_conf("255 0 165"));
    log::info!(
        "ApiSystem::getLEDColours > LED colours are: {} {} {}",
        colours.0,
        colours.1,
        colours.2
    );
    colours
}

/// `getLED(red, green, blue)`: whether the device has a colour LED, and
/// its colour. The first time, an LED found stops Batocera's handheld
/// daemon from changing it (`batocera-led-handheld block_color_changes`),
/// but in the battery mode, whose level the daemon keeps drawing.
pub fn get_led() -> Option<(i32, i32, i32)> {
    let mut l = leds();
    if l.kind != LedType::None {
        // Batocera answers without the colour; the menu reads led.colour
        drop(l);
        return Some(get_led_colours());
    }

    let mut found_addressable = false;
    if exists(RG55G1_LEDS) {
        l.kind = LedType::ScriptWithBrightness;
        log::info!("ApiSystem::getLED > Found Anbernic RG 55G1 joystick LEDs");
    }
    for entry in dir_content(&l.root) {
        if l.kind != LedType::None {
            break;
        }
        if [
            "joystick-left",
            "rgb:kbd_backlight",
            "go_s:rgb:joystick_rings",
            "go:rgb:joystick_rings",
        ]
        .iter()
        .any(|name| entry.contains(name))
        {
            l.kind = LedType::Script;
            log::info!("ApiSystem::getLED > Found handheld LED at {entry}");
        } else if (entry.contains("multicolor")
            || entry.contains(":rgb:joystick_rings")
            || entry.contains("rgb:l1"))
            && exists(&format!("{entry}/multi_intensity"))
        {
            l.colour_name = format!("{entry}/multi_intensity");
            l.kind = LedType::Unified;
            log::info!("ApiSystem::getLED > Found UNIFIED LED at {entry}");
        } else if entry.contains("left_joystick") {
            l.kind = LedType::Monochrome;
            log::info!("ApiSystem::getLED > Found MONOCHROME LED at {entry}");
            for node in MONOCHROME_NODES {
                let trigger = format!("{}/{node}/trigger", l.root);
                if exists(&trigger) {
                    write_text(&trigger, "none\n");
                }
            }
        } else if entry.contains("l:b1") {
            found_addressable = true;
        }
    }

    if l.kind == LedType::None && found_addressable {
        l.kind = LedType::Addressable;
        log::info!("ApiSystem::getLED > Found ADDRESSABLE LED type");
    }

    let kind = l.kind;
    let colour_name = l.colour_name.clone();
    drop(l);
    let colours = match kind {
        LedType::None => return None,
        LedType::Unified => {
            let value = read_text(&colour_name);
            let (red, green, blue) = from_channels(&colour_name, value.trim_end_matches('\n'));
            log::info!("ApiSystem::getLED > LED colours are:{red} {green} {blue}");
            (red, green, blue)
        }
        LedType::Monochrome => (255, 255, 255),
        LedType::Addressable | LedType::Script | LedType::ScriptWithBrightness => get_led_colours(),
    };
    if system_conf::get("led.mode") != "battery" {
        // temporarily prevent changes from external daemon
        execute_script("batocera-led-handheld block_color_changes");
    }
    Some(colours)
}

/// `isLEDMonochrome()`: the LED found is only on or off.
#[must_use]
pub fn is_led_monochrome() -> bool {
    leds().kind == LedType::Monochrome
}

/// The channels of a `multi_intensity` file, in its order (`multi_index`
/// next to it, which is not always "red green blue": the Retroid Pocket 5
/// lists "blue green red").
fn led_channels(intensity: &str) -> Vec<String> {
    let index = intensity.replace("multi_intensity", "multi_index");
    let channels: Vec<String> = read_text(&index)
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if channels.is_empty() {
        ["red", "green", "blue"].map(str::to_owned).to_vec()
    } else {
        channels
    }
}

/// The colour held by the text of the `multi_intensity` file `path`.
///
/// Batocera bug fixed: it reads the three values as red, green and blue
/// whatever the order it writes them in.
fn from_channels(path: &str, text: &str) -> (i32, i32, i32) {
    let channels = led_channels(path);
    let values: Vec<i32> = text.split_whitespace().map(stoi).collect();
    let value = |name: &str| {
        let i = channels.iter().position(|c| c == name);
        i.and_then(|i| values.get(i)).copied().unwrap_or(0)
    };
    (value("red"), value("green"), value("blue"))
}

/// `ledMultiIntensity`: a colour in the order of the `multi_intensity`
/// file `path`.
fn to_channels(path: &str, (red, green, blue): (i32, i32, i32)) -> String {
    let values: Vec<String> = led_channels(path)
        .iter()
        .map(|channel| {
            match channel.as_str() {
                "red" => red,
                "green" => green,
                "blue" => blue,
                _ => 0,
            }
            .to_string()
        })
        .collect();
    values.join(" ")
}

/// The stick LEDs of the `rgb:l1`... devices.
fn stick_leds(root: &str) -> impl Iterator<Item = String> + use<> {
    dir_content(root)
        .into_iter()
        .filter(|led| led.contains("/rgb:l") || led.contains("/rgb:r"))
}

/// `setLEDColours(red, green, blue)`, each value kept in 0-255. A mode
/// drawn by the daemon keeps its colours, unless the LED is turned off.
pub fn set_led_colours(red: i32, green: i32, blue: i32) {
    if (red, green, blue) != (0, 0, 0) && is_led_effect(&system_conf::get("led.mode")) {
        return;
    }
    let mut l = leds();
    let (red, green, blue) = (red.clamp(0, 255), green.clamp(0, 255), blue.clamp(0, 255));
    match l.kind {
        LedType::None => {}
        LedType::Unified => {
            if l.colour_name.is_empty() {
                return;
            }
            if l.colour_name.contains("rgb:l") {
                for led in stick_leds(&l.root) {
                    let path = format!("{led}/multi_intensity");
                    if exists(&path) {
                        write_text(&path, &to_channels(&path, (red, green, blue)));
                    }
                }
            } else {
                write_text(&l.colour_name, &format!("{red} {green} {blue}"));
            }
        }
        LedType::Script | LedType::ScriptWithBrightness => {
            drop(l);
            execute_script(&format!(
                "batocera-led-handheld set_color_force_dec {red} {green} {blue}"
            ));
        }
        LedType::Monochrome => {
            let on = i32::from((red, green, blue) != (0, 0, 0));
            for node in MONOCHROME_NODES {
                let path = format!("{}/{node}/brightness", l.root);
                if exists(&path) {
                    write_text(&path, &format!("{on}\n"));
                }
            }
        }
        LedType::Addressable => {
            if l.channels.is_none() {
                let mut channels: [Vec<String>; 3] = Default::default();
                for file in dir_content(&l.root) {
                    for (i, tag) in [":r", ":g", ":b"].iter().enumerate() {
                        if file.contains(tag) {
                            channels[i].push(format!("{file}/brightness"));
                        }
                    }
                }
                l.channels = Some(channels);
            }
            // the raw channels have no group brightness, so apply it to the
            // colour
            let factor = math::to_f32(brightness_from_conf().clamp(0, 100)) / 100.0;
            let scaled =
                [red, green, blue].map(|v| math::trunc_i32(math::to_f32(v) * factor + 0.5));
            if let Some(channels) = &l.channels {
                for (files, value) in channels.iter().zip(scaled) {
                    for file in files {
                        write_text(file, &value.to_string());
                    }
                }
            }
        }
    }
}

/// `led.brightness`, 100 when unset.
fn brightness_from_conf() -> i32 {
    let value = system_conf::get("led.brightness");
    if value.is_empty() { 100 } else { stoi(&value) }
}

/// `getLEDBrightness(value)`: the LED's brightness in percent, when it has
/// one (which makes an unknown LED a unified one).
pub fn get_led_brightness() -> Option<i32> {
    let mut l = leds();
    if matches!(l.kind, LedType::Script | LedType::ScriptWithBrightness) {
        drop(l);
        // not set by the user: the board's default, the one the LED daemon
        // uses (upstream f7e9efa7)
        let master = || {
            super::first_line("batocera-settings-get-master led.brightness")
                .map(|line| line.trim().to_owned())
        };
        let default = Some(system_conf::get("led.brightness"))
            .filter(|value| value.is_empty())
            .and_then(|_| master())
            .filter(|value| !value.is_empty());
        return Some(default.map_or_else(brightness_from_conf, |value| stoi(&value)));
    }
    if l.brightness.is_empty() || l.max_brightness.is_empty() {
        // raw l:r1 channels are busy when they belong to an rgb:l* group
        // (Retroid Pocket 5)
        let raw_channels = !exists(&format!("{}/rgb:l1", l.root));
        for directory in dir_content(&l.root) {
            if directory.contains("multicolor")
                || directory.contains(":rgb:joystick_rings")
                || directory.contains("rgb:l1")
                || (raw_channels && directory.contains("l:r1"))
            {
                let brightness = format!("{directory}/brightness");
                let max_brightness = format!("{directory}/max_brightness");
                if exists(&brightness) && exists(&max_brightness) {
                    l.brightness = brightness;
                    l.max_brightness = max_brightness;
                    // FORCE ENABLE: a valid path means Unified mode, unless
                    // the LEDs are raw addressable channels
                    if l.kind == LedType::None {
                        l.kind = LedType::Unified;
                    }
                    log::info!(
                        "ApiSystem::getLEDBrightness > LED brightness path resolved to {directory}"
                    );
                    break;
                }
            }
        }
    }

    if l.brightness.is_empty() {
        return None;
    }
    // a raw channel holds one colour component, not the brightness
    if l.kind == LedType::Addressable {
        drop(l);
        return Some(brightness_from_conf());
    }

    let max = stoi(&read_text(&l.max_brightness));
    if max <= 0 {
        return None;
    }
    let value = if exists(&l.brightness) {
        stoi(&read_text(&l.brightness))
    } else {
        0
    };
    // Convert raw hardware value (0-255) to percentage (0-100)
    Some((value as f32 / max as f32 * 100.0 + 0.5) as u32 as i32)
}

/// `setLEDBrightness(value)`: `value` percent of the LED's maximum (the
/// addressable channels scaled from `led.colour`).
pub fn set_led_brightness(value: i32) {
    // If we haven't resolved the path yet, try to do it now
    let unresolved = {
        let l = leds();
        // (a script has no path, and its value is not needed here)
        l.brightness.is_empty()
            && !matches!(l.kind, LedType::Script | LedType::ScriptWithBrightness)
    };
    if unresolved {
        let _ = get_led_brightness();
    }
    let value = value.clamp(0, 100);
    let l = leds();
    if matches!(l.kind, LedType::Script | LedType::ScriptWithBrightness) {
        let has_command = l.kind == LedType::ScriptWithBrightness;
        drop(l);
        system_conf::set("led.brightness", &value.to_string());
        system_conf::save();
        if has_command {
            execute_script(&format!("batocera-led-handheld set_brightness {value}"));
        } else {
            // the script applies it to the colour
            let (r, g, b) = get_led_colours();
            set_led_colours(r, g, b);
        }
        return;
    }
    if l.brightness.is_empty() {
        return;
    }

    let colour = colour_from_conf("255 255 255");
    let (mut r_base, mut g_base, mut b_base) = (255, 255, 255);
    // Simple parser for "R G B" or "RRGGBB" formats
    if colour.contains(' ') {
        let parts: Vec<&str> = colour.split(' ').collect();
        if parts.len() >= 3 {
            (r_base, g_base, b_base) = (stoi(parts[0]), stoi(parts[1]), stoi(parts[2]));
        }
    } else if colour.len() == 6 {
        let hex = |range: std::ops::Range<usize>| {
            colour
                .get(range)
                .and_then(|s| i32::from_str_radix(s, 16).ok())
                .unwrap_or(0)
        };
        (r_base, g_base, b_base) = (hex(0..2), hex(2..4), hex(4..6));
    }

    let factor = value as f32 / 100.0;
    let scaled = |base: i32| (base as f32 * factor + 0.5) as i32;

    if l.brightness.contains("rgb:l") {
        let max = stoi(&read_text(&l.max_brightness));
        let brightness_value = (factor * max as f32 + 0.5) as i32;
        for led in stick_leds(&l.root) {
            let path = format!("{led}/brightness");
            if exists(&path) {
                write_text(&path, &format!("{brightness_value}\n"));
            }
        }
    } else if l.brightness.contains("/l:") || l.brightness.contains("/r:") {
        // Batch update all addressable LED channels
        for directory in dir_content(&l.root) {
            if !(directory.contains("/l:") || directory.contains("/r:")) {
                continue;
            }
            let path = format!("{directory}/brightness");
            if !exists(&path) {
                continue;
            }
            // Check the channel suffix to apply the correct scaled color
            let out = if directory.contains(":r") {
                scaled(r_base)
            } else if directory.contains(":g") {
                scaled(g_base)
            } else if directory.contains(":b") {
                scaled(b_base)
            } else {
                continue;
            };
            write_text(&path, &format!("{out}\n"));
        }
    } else {
        // Fallback for standard devices (multicolor/joystick_rings handles
        // scaling internally)
        let max = stoi(&read_text(&l.max_brightness));
        let brightness_value = (factor * max as f32 + 0.5) as i32;
        write_text(&l.brightness, &format!("{brightness_value}\n"));
    }
}

/// `isLEDEnabled()`: `led.enabled` is not `0`.
pub fn is_led_enabled() -> bool {
    system_conf::get("led.enabled") != "0"
}

/// `setLEDEnabled(enabled)`: `led.enabled`, the LED off or back to its
/// mode, `batocera.conf` saved.
pub fn set_led_enabled(enabled: bool) {
    system_conf::set("led.enabled", if enabled { "1" } else { "0" });
    let mode = system_conf::get("led.mode");
    if !enabled {
        set_led_colours(0, 0, 0);
    } else if is_led_effect(&mode) {
        set_led_mode(&mode);
    } else {
        let (r, g, b) = get_led_colours();
        set_led_colours(r, g, b);
    }
    system_conf::save();
}

/// `setLEDMode(mode)`: `led.mode`, saved, and the effect started, or
/// `led.colour` for the static one. The daemon draws the battery levels
/// by itself.
pub fn set_led_mode(mode: &str) {
    system_conf::set("led.mode", mode);
    system_conf::save();

    execute_script("batocera-led-handheld unblock_color_changes");

    match mode {
        // the effects run for seconds, don't hold the UI while they play
        "rainbow" | "chroma" | "pulse" => {
            execute_script(&format!("batocera-led-handheld {mode} &"));
        }
        "battery" => {}
        _ => {
            // Fall back to the user's customized static colors
            let (r, g, b) = get_led_colours();
            set_led_colours(r, g, b);
        }
    }
}

/// `getLEDBatteryProfile()`: the levels of the battery mode, as
/// `level=colour` lines, then `charging=` and `full=`.
#[must_use]
pub fn get_led_battery_profile() -> Vec<String> {
    execute_enumeration_script("batocera-led-handheld battery_profile")
}

// ---- backglass ---------------------------------------------------------------

/// `backglassThemes()`: `batocera-backglass list-themes`.
pub fn backglass_themes() -> Vec<String> {
    log::debug!("ApiSystem::backglassThemes");
    execute_enumeration_script("batocera-backglass list-themes")
}

/// `restartBackglass()`.
pub fn restart_backglass() {
    log::debug!("ApiSystem::restartBackglass");
    execute_script("/usr/bin/batocera-backglass restart");
}

// ---- light guns -------------------------------------------------------------

/// `replugControllers_sindenguns`: Batocera's script restarts its Sinden
/// software, which reads the gun settings (`controllers.guns.*`) again.
pub fn replug_controllers_sinden_guns() {
    log::debug!("ApiSystem::replugControllers_sindenguns");
    execute_script("/usr/bin/virtual-sindenlightgun-remap");
}
