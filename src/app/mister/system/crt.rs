//! MiSTerStation on a CRT through Main_MiSTer's analog output, phase 1
//! (SYSTEM SETTINGS > DISPLAY > CRT OUTPUT, `docs/porting/mister-crt.md`):
//! the `[Menu]` options of `MiSTer.ini` that make stock Main show the
//! Linux framebuffer on the analog output at the menu's native timing
//! (Main #1337's `fb_terminal=2`, read by the official menu core's
//! `console_out`):
//!
//! | option | 15 KHZ | 31 KHZ |
//! |---|---|---|
//! | `fb_terminal` | 2 | 2 |
//! | `vga_scaler` | 0 | 0 |
//! | `direct_video` | 0 | 0 |
//! | `forced_scandoubler` | 0 | 1 |
//!
//! Main's `video_fb_config` then sizes its console 640x240 (288 with
//! `menu_pal`; twice the rows with `forced_scandoubler`): `con_crt`. Only
//! the `[Menu]` section is written: the cores keep the user's own options.
//!
//! Writes go through [`IniFile`] (the conflict check, `MiSTer.ini.bak`,
//! atomic replacement), then the file is read back with Main's parser in
//! the menu core's context: what Main will read must be the output asked
//! for, else the change is undone.
//!
//! Rollback: the first change records what `[Menu]` held for the four
//! options and the file's bytes ([`STATE_FILE`], [`ORIGINAL_FILE`] under
//! the SD card's `misterstation/`, as the RetroAchievements Main installer
//! keeps its rollback state). OFF puts the original file back byte for
//! byte when nothing else changed in it since (it holds the original with
//! only this module's four lines changed); otherwise each option gets its
//! recorded value back (or its line removed when it had none), the rest
//! of the user's later edits kept. A state file left for another INI (an
//! alternative INI selected since) is rolled back before a new change.
//!
//! Cost: nothing until the DISPLAY screen opens (then one read and parse
//! of the INI, about 20 KB, on the background worker); a change writes
//! the INI and its backup (two atomic writes of about 20 KB) and, the
//! first time, the state and the copy.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::ini::{self, Config, IniDocument, IniFile, ParseContext};
use super::{Roots, atomic, main_root_dir};

/// The section written: the menu core's (Main compares section names
/// without case; `MENU` is its core name).
pub const SECTION: &str = "Menu";

/// What was recorded at the first change (relative to the SD card).
pub const STATE_FILE: &str = "misterstation/crt-output.txt";

/// The INI's bytes before the first change (relative to the SD card;
/// absent when the INI did not exist).
pub const ORIGINAL_FILE: &str = "misterstation/crt-output.ini";

/// The options written, in this order.
pub const KEYS: [&str; 4] = [
    "fb_terminal",
    "vga_scaler",
    "direct_video",
    "forced_scandoubler",
];

/// The CRT OUTPUT choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrtOutput {
    /// Main's console sized for its scaler (HDMI, or VGA through
    /// `vga_scaler`).
    Off,
    /// 640x240 (288 with `menu_pal`) at 15 kHz: 240p, the default when
    /// turned on (the owner's decision, Degauss's default).
    Khz15,
    /// 640x480 (576) at 31 kHz: `forced_scandoubler`.
    Khz31,
}

impl CrtOutput {
    /// The values of [`KEYS`] for this output (`None` for [`Self::Off`]).
    #[must_use]
    pub fn values(self) -> Option<[&'static str; 4]> {
        match self {
            Self::Off => None,
            Self::Khz15 => Some(["2", "0", "0", "0"]),
            Self::Khz31 => Some(["2", "0", "0", "1"]),
        }
    }

    /// The output Main's options give the menu core: Main's `con_crt`
    /// (`fb_terminal == 2 && !vga_scaler && !video_is_direct()`), 31 kHz
    /// with `forced_scandoubler`.
    #[must_use]
    pub fn of_config(cfg: &Config) -> Self {
        let get = |name| cfg.uint(name).unwrap_or(0);
        if get("fb_terminal") != 2 || get("vga_scaler") != 0 || get("direct_video") != 0 {
            Self::Off
        } else if get("forced_scandoubler") != 0 {
            Self::Khz31
        } else {
            Self::Khz15
        }
    }
}

/// What [`STATE_FILE`] records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    /// The INI changed.
    ini: PathBuf,
    /// It existed before the first change.
    existed: bool,
    /// The `[Menu]` values of [`KEYS`] before it (`None`: not set there).
    previous: [Option<String>; 4],
}

impl State {
    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "ini" => s.ini = PathBuf::from(value),
                "existed" => s.existed = value == "1",
                _ => {
                    if let Some(i) = key
                        .strip_prefix("previous.")
                        .and_then(|k| KEYS.iter().position(|x| *x == k))
                    {
                        s.previous[i] = Some(value.to_owned());
                    }
                }
            }
        }
        s
    }

    fn text(&self) -> String {
        let mut text = format!(
            "# MiSTerStation's CRT OUTPUT: what the INI's [{SECTION}] held before it\n\
             ini={}\nexisted={}\n",
            self.ini.display(),
            u8::from(self.existed)
        );
        for (key, value) in KEYS.iter().zip(&self.previous) {
            if let Some(v) = value {
                let _ = writeln!(text, "previous.{key}={v}");
            }
        }
        text
    }
}

/// An error, as the screen shows it.
pub type Error = String;

fn io_error(what: &Path, e: &std::io::Error) -> Error {
    format!("{}: {e}", what.display())
}

/// The INI Main reads ([`ini::main_ini_path`] in Main's root).
fn ini_path(roots: &Roots) -> Result<PathBuf, Error> {
    ini::main_ini_path(roots, &main_root_dir(roots))
        .ok_or_else(|| "the alternative INI selected in Main's menu is gone".to_owned())
}

/// The output `path`'s options give the menu core (Main's defaults when
/// the file is missing).
fn output_of(path: &Path) -> CrtOutput {
    CrtOutput::of_config(&ini::parse_file(path, &ParseContext::menu(None)).config)
}

/// The output the INI Main reads gives the menu core.
///
/// # Errors
///
/// The selected alternative INI is gone.
pub fn status(roots: &Roots) -> Result<CrtOutput, Error> {
    Ok(output_of(&ini_path(roots)?))
}

fn read_state(roots: &Roots) -> Option<State> {
    std::fs::read_to_string(roots.media_fat.join(STATE_FILE))
        .ok()
        .map(|t| State::parse(&t))
}

/// Sets the CRT output in the INI Main reads. Returns whether the INI
/// changed (Main reads it when it restarts: the caller reloads the menu
/// core).
///
/// # Errors
///
/// The INI cannot be read, written or read back as asked; nothing is left
/// half changed.
pub fn set(roots: &Roots, output: CrtOutput) -> Result<bool, Error> {
    let path = ini_path(roots)?;
    let Some(values) = output.values() else {
        return turn_off(roots, &path);
    };
    let mut changed = false;
    // one INI at a time: a state left for another one is rolled back
    if let Some(state) = read_state(roots)
        && state.ini != path
    {
        changed |= turn_off(roots, &path)?;
    }
    let mut file = IniFile::open(&path).map_err(|e| e.to_string())?;
    if read_state(roots).is_none() {
        record(roots, &path, &file)?;
    }
    set_values(&mut file.doc, values)?;
    changed |= file.save().map_err(|e| e.to_string())?;
    // read back: what Main will read
    let read = output_of(&path);
    if read != output {
        log::error!(
            "MiSTer: {} reads back as {read:?}, not {output:?}: CRT output undone",
            path.display()
        );
        turn_off(roots, &path)?;
        return Err(format!(
            "{} does not read back as written (a later section sets these options)",
            path.display()
        ));
    }
    log::info!(
        "MiSTer: CRT output {output:?} written to {}",
        path.display()
    );
    Ok(changed)
}

/// Writes [`STATE_FILE`] and [`ORIGINAL_FILE`] for `file` (as loaded).
fn record(roots: &Roots, path: &Path, file: &IniFile) -> Result<(), Error> {
    let state = State {
        ini: path.to_path_buf(),
        existed: file.exists(),
        previous: KEYS.map(|k| file.doc.get(SECTION, k)),
    };
    let state_path = roots.media_fat.join(STATE_FILE);
    if let Some(dir) = state_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    }
    let original = roots.media_fat.join(ORIGINAL_FILE);
    if file.exists() {
        let data = std::fs::read(path).map_err(|e| io_error(path, &e))?;
        atomic::write_atomic(&original, &data, None).map_err(|e| io_error(&original, &e))?;
    }
    // the state last: it is what tells a rollback is possible
    atomic::write_atomic(&state_path, state.text().as_bytes(), None)
        .map_err(|e| io_error(&state_path, &e))
}

fn set_values(doc: &mut IniDocument, values: [&str; 4]) -> Result<(), Error> {
    for (key, value) in KEYS.iter().zip(values) {
        doc.set(SECTION, key, value).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Puts back what [`STATE_FILE`] recorded (see the module docs); without
/// one, `fb_terminal=1` in `[Menu]` of `current` (Main's default) when its
/// options give a CRT output.
fn turn_off(roots: &Roots, current: &Path) -> Result<bool, Error> {
    let Some(state) = read_state(roots) else {
        if output_of(current) == CrtOutput::Off {
            return Ok(false);
        }
        let mut file = IniFile::open(current).map_err(|e| e.to_string())?;
        file.doc
            .set(SECTION, "fb_terminal", "1")
            .map_err(|e| e.to_string())?;
        let changed = file.save().map_err(|e| e.to_string())?;
        log::info!("MiSTer: CRT output turned off in {}", current.display());
        return Ok(changed);
    };
    let path = state.ini.clone();
    let original_path = roots.media_fat.join(ORIGINAL_FILE);
    let original = if state.existed {
        Some(std::fs::read(&original_path).map_err(|e| io_error(&original_path, &e))?)
    } else {
        None
    };
    let mut file = IniFile::open(&path).map_err(|e| e.to_string())?;
    let changed = if untouched_since(&state, original.as_deref(), &file)? {
        restore_bytes(&mut file, original.as_deref())?
    } else {
        restore_values(&mut file, &state)?
    };
    for f in [STATE_FILE, ORIGINAL_FILE] {
        match std::fs::remove_file(roots.media_fat.join(f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(&roots.media_fat.join(f), &e)),
        }
    }
    log::info!("MiSTer: CRT output turned off in {}", path.display());
    Ok(changed)
}

/// Whether `file` holds the original with only [`set_values`]'s changes
/// (for either output). A file that did not exist was created from
/// Main's example ([`IniFile::open`]), compared with it.
fn untouched_since(state: &State, original: Option<&[u8]>, file: &IniFile) -> Result<bool, Error> {
    if !file.exists() {
        // removed since: the original put back, if any
        return Ok(true);
    }
    let start = match original {
        Some(data) => IniDocument::from_bytes(data).map_err(|e| e.to_string())?,
        None if state.existed => return Ok(false),
        None => {
            let example = file.path().with_file_name(ini::EXAMPLE_INI_NAME);
            match std::fs::read(&example) {
                Ok(data) => IniDocument::from_bytes(&data).map_err(|e| e.to_string())?,
                Err(_) => IniDocument::new(),
            }
        }
    };
    let current = file.doc.to_bytes();
    for output in [CrtOutput::Khz15, CrtOutput::Khz31] {
        let mut doc = start.clone();
        set_values(&mut doc, output.values().expect("an output"))?;
        if doc.to_bytes() == current {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The original bytes back (`None`: the file did not exist, removed).
fn restore_bytes(file: &mut IniFile, original: Option<&[u8]>) -> Result<bool, Error> {
    match original {
        Some(data) => {
            file.doc = IniDocument::from_bytes(data).map_err(|e| e.to_string())?;
            file.save().map_err(|e| e.to_string())
        }
        None if file.exists() => {
            let path = file.path().to_path_buf();
            std::fs::remove_file(&path).map_err(|e| io_error(&path, &e))?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Each option's recorded value back, or its line removed.
fn restore_values(file: &mut IniFile, state: &State) -> Result<bool, Error> {
    for (key, previous) in KEYS.iter().zip(&state.previous) {
        match previous {
            Some(v) => {
                file.doc.set(SECTION, key, v).map_err(|e| e.to_string())?;
            }
            None => {
                if let Some(current) = file.doc.get(SECTION, key) {
                    file.doc
                        .remove_value(SECTION, key, &current)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
    }
    file.save().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
