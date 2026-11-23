//! Batocera's `ApiSystem` for the LED hardware (the `/sys/class/leds`
//! devices of handhelds and joystick rings) and the backglass screen
//! (`batocera-backglass`).
//!
//! The LED type and paths are looked for once, at the first question, and
//! kept (Batocera's `mSystemLedType`, `LED_COLOUR_NAME`,
//! `LED_BRIGHTNESS_VALUE`); nothing is read before SYSTEM SETTINGS opens.
//!
//! Batocera bug fixed: a colour file or `led.colour` value that is not
//! three numbers threw from `std::stoi` and ended Batocera's ES; such a
//! value reads as 0 here.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{execute_enumeration_script, execute_script};
use crate::core::system_conf;

/// `mSystemLedType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LedType {
    None,
    /// One `multi_intensity` file for the colour.
    Unified,
    /// One `brightness` file per channel (`l:r1`, `l:g1`, `l:b1`...).
    Addressable,
}

struct Leds {
    root: String,
    kind: LedType,
    /// `LED_COLOUR_NAME`: the `multi_intensity` file (`notfound`).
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
/// daemon from changing it (`batocera-led-handheld block_color_changes`).
pub fn get_led() -> Option<(i32, i32, i32)> {
    let mut l = leds();
    if l.kind != LedType::None {
        // Batocera answers without the colour; the menu reads led.colour
        drop(l);
        return Some(get_led_colours());
    }

    let mut found_addressable = false;
    for entry in dir_content(&l.root) {
        if entry.contains("multicolor")
            || entry.contains(":rgb:joystick_rings")
            || entry.contains("rgb:l1")
        {
            let colour_path = format!("{entry}/multi_intensity");
            if exists(&colour_path) {
                l.colour_name = colour_path;
                l.kind = LedType::Unified;
                log::info!("ApiSystem::getLED > Found UNIFIED LED at {entry}");
                break;
            }
        }
        if entry.contains("l:b1") {
            found_addressable = true;
        }
    }

    if l.kind == LedType::None && found_addressable {
        l.kind = LedType::Addressable;
        log::info!("ApiSystem::getLED > Found ADDRESSABLE LED type");
    }

    match l.kind {
        LedType::None => {
            l.colour_name = "notfound".to_owned();
            None
        }
        LedType::Unified if exists(&l.colour_name) => {
            let value = read_text(&l.colour_name);
            let value = value.trim_end_matches('\n');
            let (a, b, c) = parse_three(value);
            // the rgb:l files hold blue, green, red
            let colours = if l.colour_name.contains("rgb:l") {
                (c, b, a)
            } else {
                (a, b, c)
            };
            drop(l);
            // temporarily prevent changes from external daemon
            execute_script("batocera-led-handheld block_color_changes");
            log::info!(
                "ApiSystem::getLED > LED colours are:{} {} {}",
                colours.0,
                colours.1,
                colours.2
            );
            Some(colours)
        }
        LedType::Addressable => {
            drop(l);
            let colours = get_led_colours();
            execute_script("batocera-led-handheld block_color_changes");
            Some(colours)
        }
        LedType::Unified => None,
    }
}

/// `setLEDColours(red, green, blue)`, each value kept in 0-255.
pub fn set_led_colours(red: i32, green: i32, blue: i32) {
    let mut l = leds();
    let (red, green, blue) = (red.clamp(0, 255), green.clamp(0, 255), blue.clamp(0, 255));
    match l.kind {
        LedType::None => {}
        LedType::Unified => {
            if l.colour_name.is_empty() || l.colour_name == "notfound" {
                return;
            }
            if l.colour_name.contains("rgb:l") {
                let content = format!("{blue} {green} {red}");
                for i in 1..=7 {
                    write_text(&format!("{}/rgb:l{i}/multi_intensity", l.root), &content);
                    write_text(&format!("{}/rgb:r{i}/multi_intensity", l.root), &content);
                }
            } else {
                write_text(&l.colour_name, &format!("{red} {green} {blue}"));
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
            if let Some(channels) = &l.channels {
                for (files, value) in channels.iter().zip([red, green, blue]) {
                    for file in files {
                        write_text(file, &value.to_string());
                    }
                }
            }
        }
    }
}

/// `getLEDBrightness(value)`: the LED's brightness in percent, when it has
/// one (which makes it a unified LED).
pub fn get_led_brightness() -> Option<i32> {
    let mut l = leds();
    if l.brightness.is_empty() || l.max_brightness.is_empty() {
        for directory in dir_content(&l.root) {
            if directory.contains("multicolor")
                || directory.contains(":rgb:joystick_rings")
                || directory.contains("rgb:l1")
                || directory.contains("l:r1")
            {
                let brightness = format!("{directory}/brightness");
                let max_brightness = format!("{directory}/max_brightness");
                if exists(&brightness) && exists(&max_brightness) {
                    l.brightness = brightness;
                    l.max_brightness = max_brightness;
                    // FORCE ENABLE: If we found a valid path, we MUST be in
                    // Unified mode
                    l.kind = LedType::Unified;
                    log::info!(
                        "ApiSystem::getLEDBrightness > LED brightness path resolved to {directory}"
                    );
                    break;
                }
            }
        }
    }

    if l.kind != LedType::Unified || l.brightness == "notfound" || l.brightness.is_empty() {
        return None;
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
    if leds().brightness.is_empty() {
        let _ = get_led_brightness();
    }
    let l = leds();
    if l.kind != LedType::Unified || l.brightness == "notfound" || l.brightness.is_empty() {
        return;
    }

    let value = value.clamp(0, 100);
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
        for i in 1..=7 {
            write_text(
                &format!("{}/rgb:l{i}/brightness", l.root),
                &format!("{brightness_value}\n"),
            );
            write_text(
                &format!("{}/rgb:r{i}/brightness", l.root),
                &format!("{brightness_value}\n"),
            );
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

/// `setLEDEnabled(enabled)`: `led.enabled`, the LED off or back to
/// `led.colour`, `batocera.conf` saved.
pub fn set_led_enabled(enabled: bool) {
    system_conf::set("led.enabled", if enabled { "1" } else { "0" });
    if enabled {
        let mut it = colour_from_conf("255 0 165")
            .split_whitespace()
            .map(stoi)
            .collect::<Vec<_>>()
            .into_iter();
        let (r, g, b) = (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        );
        set_led_colours(r, g, b);
    } else {
        set_led_colours(0, 0, 0);
    }
    system_conf::save();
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
