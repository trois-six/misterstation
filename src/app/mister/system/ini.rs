//! `MiSTer.ini` as Main_MiSTer reads it (`cfg.cpp` at `afb917f`): the
//! option table (`ini_vars`), the defaults (`cfg_parse`), the line,
//! section and value rules, the error list, and the alternative INI files
//! (`cfg_get_name`, `altcfg`, read and written as Main's OSD does; the
//! names as `cfg.cpp` at `ac2e102` lists them). Main never writes the
//! INI; the writer side ([`IniDocument`], [`IniFile`], [`validate`],
//! [`MENU_OPTIONS`]) edits it for the system menus without reformatting
//! it, and only writes values Main reads back without an error.
//!
//! The parser is a function-by-function port of `ini_getline`,
//! `ini_get_section`, `ini_parse_var`, `ini_parse_numeric`, `ini_parse`
//! and `cfg_parse`, so the menus show the values Main will use, including
//! its quirks (listed in `docs/porting/mister-system.md`):
//!
//! * `;` ends a line anywhere; characters outside alphanumerics, space,
//!   tab and ``[]()-+/=#$@_,.!*:~`` are dropped silently (quotes, CR,
//!   UTF-8); a NUL byte ends the file.
//! * Variables before the first matching section are ignored; a section
//!   header that does not match ends the current one.
//! * `[video=<mode>]`: the name is compared with `video` over the length
//!   before `=` only, so `[vid=...]` is a video section too.
//! * Errors are kept up to 4 and are reported again by the second pass
//!   (the one looking for `[video=WxH]` without the refresh rate).
//! * `STRING` values keep one character less than their buffer can hold
//!   (`snprintf(var, sizeof - 1, ...)`).
//! * Numbers go through `strtoul`/`strtol`/`strtof` with base 0 on 32-bit
//!   ARM (`long` is 32 bits): `0x` hex, leading-`0` octal, `-1` as an
//!   unsigned is `0xFFFFFFFF`, values are clamped to the option's range.
//!
//! Cost: nothing until a menu parses a file; a parse reads the file once
//! (about 20 KB) and holds the 113 values (a few KB) while the menu is
//! open. An edit holds the file's lines (about 20 KB) while the menu is
//! open; applying it re-reads the file and writes it and its backup
//! (two atomic writes of about 20 KB), only when something changed.

use std::io;
use std::path::{Path, PathBuf};

/// `ini_vartypes_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarType {
    Uint8,
    Uint16,
    Int16,
    Uint32,
    Int32,
    Hex16,
    Hex32,
    Float,
    /// `STRING`: `max` is the `snprintf` size (one more than the longest
    /// value kept).
    Str,
    /// `UINT32ARR`: a list (Main's array holds 255 values).
    Uint32Arr,
    /// `HEX32ARR`.
    Hex32Arr,
    /// `STRINGARR`: `min` is the number of items, `max` the item size.
    StrArr,
}

impl VarType {
    fn is_hex(self) -> bool {
        matches!(self, VarType::Hex16 | VarType::Hex32 | VarType::Hex32Arr)
    }
}

/// `ini_var_t`, without the pointer to the `cfg` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IniVar {
    /// Upper-case name, as Main reports it in errors.
    pub name: &'static str,
    pub ty: VarType,
    pub min: i64,
    pub max: i64,
}

const fn var(name: &'static str, ty: VarType, min: i64, max: i64) -> IniVar {
    IniVar { name, ty, min, max }
}

use VarType::{
    Float, Hex16, Hex32, Hex32Arr, Int16, Int32, Str, StrArr, Uint8, Uint16, Uint32, Uint32Arr,
};

/// `ini_vars`, in Main's order. `STRING` and `STRINGARR` sizes are
/// evaluated from `cfg.h` (`sizeof(cfg.x) - 1`...).
pub static INI_VARS: [IniVar; 113] = [
    var("YPBPR", Uint8, 0, 1),
    var("COMPOSITE_SYNC", Uint8, 0, 1),
    var("FORCED_SCANDOUBLER", Uint8, 0, 1),
    var("VGA_SCALER", Uint8, 0, 1),
    var("VGA_SOG", Uint8, 0, 1),
    var("KEYRAH_MODE", Hex32, 0, 0xFFFFFFFF),
    var("RESET_COMBO", Uint8, 0, 3),
    var("KEY_MENU_AS_RGUI", Uint8, 0, 1),
    var("VIDEO_MODE", Str, 0, 1023),
    var("VIDEO_MODE_PAL", Str, 0, 1023),
    var("VIDEO_MODE_NTSC", Str, 0, 1023),
    var("VIDEO_INFO", Uint8, 0, 10),
    var("VSYNC_ADJUST", Uint8, 0, 2),
    var("HDMI_AUDIO_96K", Uint8, 0, 1),
    var("DVI_MODE", Uint8, 0, 1),
    var("HDMI_LIMITED", Uint8, 0, 2),
    var("HDMI_CEC", Uint8, 0, 1),
    var("HDMI_CEC_SLEEP", Uint8, 0, 1),
    var("HDMI_CEC_WAKE", Uint8, 0, 1),
    var("HDMI_CEC_INPUT_MODE", Uint8, 0, 1),
    var("HDMI_CEC_POWER_ON", Uint8, 0, 1),
    var("HDMI_CEC_CLOCK", Float, 0, 100),
    var("KBD_NOMOUSE", Uint8, 0, 1),
    var("MOUSE_THROTTLE", Uint8, 1, 100),
    var("BOOTSCREEN", Uint8, 0, 1),
    var("VSCALE_MODE", Uint8, 0, 5),
    var("VSCALE_BORDER", Uint16, 0, 399),
    var("RBF_HIDE_DATECODE", Uint8, 0, 1),
    var("MENU_PAL", Uint8, 0, 1),
    var("BOOTCORE", Str, 0, 255),
    var("BOOTCORE_TIMEOUT", Int16, 2, 30),
    var("FONT", Str, 0, 1023),
    var("FB_SIZE", Uint8, 0, 4),
    var("FB_TERMINAL", Uint8, 0, 2),
    var("OSD_TIMEOUT", Int16, 0, 3600),
    var("DIRECT_VIDEO", Uint8, 0, 2),
    var("OSD_ROTATE", Uint8, 0, 3),
    var("DEADZONE", StrArr, 32, 256),
    var("DPAD_THRESHOLD", Uint8, 5, 95),
    var("GAMEPAD_DEFAULTS", Uint8, 0, 1),
    var("RECENTS", Uint8, 0, 1),
    var("CONTROLLER_INFO", Uint8, 0, 10),
    var("REFRESH_MIN", Float, 0, 150),
    var("REFRESH_MAX", Float, 0, 150),
    var("JAMMA_VID", Hex16, 0, 65535),
    var("JAMMA_PID", Hex16, 0, 65535),
    var("JAMMA2_VID", Hex16, 0, 65535),
    var("JAMMA2_PID", Hex16, 0, 65535),
    var("SNIPER_MODE", Uint8, 0, 1),
    var("BROWSE_EXPAND", Uint8, 0, 1),
    var("LOGO", Uint8, 0, 1),
    var("SHARED_FOLDER", Str, 0, 1023),
    var("NO_MERGE_VID", Hex16, 0, 65535),
    var("NO_MERGE_PID", Hex16, 0, 65535),
    var("NO_MERGE_VIDPID", Hex32Arr, 0, 0xFFFFFFFF),
    var("CUSTOM_ASPECT_RATIO_1", Str, 0, 15),
    var("CUSTOM_ASPECT_RATIO_2", Str, 0, 15),
    var("SPINNER_VID", Hex16, 0, 65535),
    var("SPINNER_PID", Hex16, 0, 65535),
    var("SPINNER_AXIS", Uint8, 0, 2),
    var("SPINNER_THROTTLE", Int32, -10000, 10000),
    var("AFILTER_DEFAULT", Str, 0, 1022),
    var("VFILTER_DEFAULT", Str, 0, 1022),
    var("VFILTER_VERTICAL_DEFAULT", Str, 0, 1022),
    var("VFILTER_SCANLINES_DEFAULT", Str, 0, 1022),
    var("SHMASK_DEFAULT", Str, 0, 1022),
    var("SHMASK_MODE_DEFAULT", Uint8, 0, 255),
    var("PRESET_DEFAULT", Str, 0, 1022),
    var("LOG_FILE_ENTRY", Uint8, 0, 1),
    var("BT_AUTO_DISCONNECT", Uint32, 0, 180),
    var("BT_RESET_BEFORE_PAIR", Uint8, 0, 1),
    var("WAITMOUNT", Str, 0, 1023),
    var("RUMBLE", Uint8, 0, 1),
    var("WHEEL_FORCE", Uint8, 0, 100),
    var("WHEEL_RANGE", Uint16, 0, 1000),
    var("HDMI_GAME_MODE", Uint8, 0, 1),
    var("VRR_MODE", Uint8, 0, 4),
    var("VRR_VESA_FRAMERATE", Uint8, 0, 255),
    var("VIDEO_OFF", Int16, 0, 3600),
    var("VIDEO_OFF_LOGO", Uint8, 0, 1),
    var("PLAYER_1_CONTROLLER", StrArr, 8, 256),
    var("PLAYER_2_CONTROLLER", StrArr, 8, 256),
    var("PLAYER_3_CONTROLLER", StrArr, 8, 256),
    var("PLAYER_4_CONTROLLER", StrArr, 8, 256),
    var("PLAYER_5_CONTROLLER", StrArr, 8, 256),
    var("PLAYER_6_CONTROLLER", StrArr, 8, 256),
    var("DISABLE_AUTOFIRE", Uint8, 0, 1),
    var("VIDEO_BRIGHTNESS", Uint8, 0, 100),
    var("VIDEO_CONTRAST", Uint8, 0, 100),
    var("VIDEO_SATURATION", Uint8, 0, 100),
    var("VIDEO_HUE", Uint16, 0, 360),
    var("VIDEO_GAIN_OFFSET", Str, 0, 256),
    var("HDR", Uint8, 0, 2),
    var("HDR_MAX_NITS", Uint16, 100, 10000),
    var("HDR_AVG_NITS", Uint16, 100, 10000),
    var("VGA_MODE", Str, 0, 15),
    var("NTSC_MODE", Uint8, 0, 2),
    var("CONTROLLER_UNIQUE_MAPPING", Uint32Arr, 0, 0xFFFFFFFF),
    var("OSD_LOCK", Str, 0, 24),
    var("OSD_LOCK_TIME", Uint16, 0, 60),
    var("DEBUG", Uint8, 0, 2),
    var("LOOKAHEAD", Uint8, 0, 1),
    var("MAIN", Str, 0, 1023),
    var("VFILTER_INTERLACE_DEFAULT", Str, 0, 1022),
    var("AUTOFIRE_RATES", Str, 0, 3071),
    var("AUTOFIRE_ON_DIRECTIONS", Uint8, 0, 1),
    var("SCREENSHOT_IMAGE_FORMAT", Str, 0, 15),
    var("SCREENSHOT_INFO", Uint8, 0, 1),
    var("XBE2_SHIFT", Uint16, 0, 559),
    var("SPD_QUIRK", Uint8, 0, 3),
    var("HDMI_OFF", Uint16, 0, 1440),
    var("KEYBOARD_AS_JOYSTICK", Hex32Arr, 0, 0xFFFFFFFF),
    var("SANITY_CHECK", Uint8, 0, 1),
];

/// Index of an option in [`INI_VARS`], by name, case-insensitively (the
/// last match, as `ini_parse_var`'s loop; names are unique anyway).
pub fn find_var(name: &str) -> Option<usize> {
    INI_VARS
        .iter()
        .rposition(|v| strcasecmp(name.as_bytes(), v.name.as_bytes()) == 0)
}

/// Capacity of Main's `UINT32ARR`/`HEX32ARR` arrays: `uint32_t[256]`
/// whose element 0 is the count.
pub const ARRAY_CAPACITY: usize = 255;

/// `CFG_ERRORS_MAX`.
pub const ERRORS_MAX: usize = 4;
/// `CFG_ERRORS_STRLEN`: errors keep 127 characters.
const ERRORS_STRLEN: usize = 128;
/// `INI_LINE_SIZE`: lines keep 1023 characters.
const LINE_SIZE: usize = 1024;

/// The value of one option.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `UINT*` and `HEX*` options.
    Uint(u32),
    /// `INT*` options.
    Int(i32),
    /// `FLOAT` options.
    Float(f32),
    /// `STRING` options.
    Str(String),
    /// `STRINGARR` options: the non-empty items, in order.
    StrList(Vec<String>),
    /// `UINT32ARR` and `HEX32ARR` options.
    UintList(Vec<u32>),
}

/// The values of all the options (Main's `cfg_t`), indexed like
/// [`INI_VARS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    values: Vec<Value>,
}

impl Config {
    /// `cfg_parse`'s defaults: all zero or empty, then `composite_sync=1`,
    /// `bootscreen=1`, `fb_terminal=1`, `controller_info=6`... Note that
    /// `dvi_mode` defaults to 2 ("auto"), outside its 0-1 range.
    pub fn defaults() -> Self {
        let mut values: Vec<Value> = INI_VARS
            .iter()
            .map(|v| match v.ty {
                VarType::Int16 | VarType::Int32 => Value::Int(0),
                VarType::Float => Value::Float(0.0),
                VarType::Str => Value::Str(String::new()),
                VarType::StrArr => Value::StrList(Vec::new()),
                VarType::Uint32Arr | VarType::Hex32Arr => Value::UintList(Vec::new()),
                _ => Value::Uint(0),
            })
            .collect();
        let mut set = |name: &str, value: Value| {
            if let Some(i) = find_var(name) {
                values[i] = value;
            }
        };
        set("COMPOSITE_SYNC", Value::Uint(1));
        set("BOOTSCREEN", Value::Uint(1));
        set("FB_TERMINAL", Value::Uint(1));
        set("CONTROLLER_INFO", Value::Uint(6));
        set("BROWSE_EXPAND", Value::Uint(1));
        set("LOGO", Value::Uint(1));
        set("RUMBLE", Value::Uint(1));
        set("DPAD_THRESHOLD", Value::Uint(50));
        set("WHEEL_FORCE", Value::Uint(50));
        set("DVI_MODE", Value::Uint(2));
        set("LOOKAHEAD", Value::Uint(1));
        set("HDMI_CEC_INPUT_MODE", Value::Uint(1));
        set("HDMI_CEC_POWER_ON", Value::Uint(1));
        set("HDR_MAX_NITS", Value::Uint(1000));
        set("HDR_AVG_NITS", Value::Uint(250));
        set("VIDEO_BRIGHTNESS", Value::Uint(50));
        set("VIDEO_CONTRAST", Value::Uint(50));
        set("VIDEO_SATURATION", Value::Uint(100));
        set("VIDEO_GAIN_OFFSET", Value::Str("1, 0, 1, 0, 1, 0".into()));
        set("MAIN", Value::Str("MiSTer".into()));
        set("AUTOFIRE_RATES", Value::Str("10,15,30".into()));
        set("SCREENSHOT_IMAGE_FORMAT", Value::Str("png".into()));
        set("SCREENSHOT_INFO", Value::Uint(1));
        Self { values }
    }

    /// The value of option `index` of [`INI_VARS`].
    #[cfg(test)]
    pub fn value(&self, index: usize) -> &Value {
        &self.values[index]
    }

    /// The value of an option, by name (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&Value> {
        find_var(name).map(|i| &self.values[i])
    }

    /// An unsigned or hexadecimal option.
    pub fn uint(&self, name: &str) -> Option<u32> {
        match self.get(name)? {
            Value::Uint(v) => Some(*v),
            _ => None,
        }
    }

    /// A signed option.
    #[cfg(test)]
    pub fn int(&self, name: &str) -> Option<i32> {
        match self.get(name)? {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// A float option.
    #[cfg(test)]
    pub fn float(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            Value::Float(v) => Some(*v),
            _ => None,
        }
    }

    /// A string option.
    pub fn str(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Str(v) => Some(v),
            _ => None,
        }
    }

    fn set(&mut self, name: &str, value: Value) {
        if let Some(i) = find_var(name) {
            self.values[i] = value;
        }
    }
}

/// What `ini_get_section` compares section names with: the running core
/// and the current video output mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseContext {
    /// `user_io_get_core_name(0)`.
    pub core_name: String,
    /// `user_io_get_core_name(1)` (`orig_name`).
    pub orig_name: String,
    /// `is_arcade()`.
    pub is_arcade: bool,
    /// `arcade_is_vertical()`.
    pub is_vertical: bool,
    /// `video_get_core_mode_name(1)` (`"1920x1080@60.0"`); `None` when
    /// unknown, then no `[video=...]` section matches.
    pub vmode: Option<String>,
    /// `video_get_core_mode_name(0)` (`"1920x1080"`).
    pub vmode_no_refresh: Option<String>,
}

impl ParseContext {
    /// The menu core (where MiSTerStation runs): core name `MENU`, not an
    /// arcade core.
    pub fn menu(vmode: Option<(u32, u32, u32)>) -> Self {
        let (vmode, vmode_no_refresh) = match vmode {
            Some((w, h, vtime)) => {
                let (a, b) = video_mode_names(w, h, vtime);
                (Some(a), Some(b))
            }
            None => (None, None),
        };
        Self {
            core_name: crate::app::mister::paths::MENU_CORE_NAME.into(),
            orig_name: crate::app::mister::paths::MENU_CORE_NAME.into(),
            is_arcade: false,
            is_vertical: false,
            vmode,
            vmode_no_refresh,
        }
    }
}

/// `video_get_core_mode_name(1)` and `(0)`: `"%dx%d@%.1f"` with the
/// refresh rate `100000000 / vtime` computed in `float` (0 when `vtime` is
/// 0), and `"%dx%d"`.
pub fn video_mode_names(width: u32, height: u32, vtime: u32) -> (String, String) {
    let vrate: f32 = if vtime != 0 {
        100_000_000f32 / vtime as f32
    } else {
        0.0
    };
    (
        format!("{width}x{height}@{:.1}", f64::from(vrate)),
        format!("{width}x{height}"),
    )
}

/// The result of [`parse`]: what Main's `cfg` holds after `cfg_parse`.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub config: Config,
    /// `cfg_errors`: at most [`ERRORS_MAX`], each at most 127 characters.
    pub errors: Vec<String>,
    /// `cfg_has_video_sections()`.
    pub has_video_sections: bool,
    /// Whether a `[video=...]` section matched.
    pub using_video_section: bool,
    /// Not Main's: every option Main reported as unknown (all of them, not
    /// only the first [`ERRORS_MAX`] errors), each once (ignoring case), in
    /// order. An unknown option is ignored by Main: a typo, or an option of
    /// another Main release (the `MiSTer_example.ini` of a newer release
    /// names options an older Main does not have).
    pub unknown_options: Vec<String>,
    /// Not Main's: the errors of [`Self::errors`] that are not unknown
    /// options (values Main could not read), at most [`ERRORS_MAX`].
    pub value_errors: Vec<String>,
}

impl Parsed {
    /// `cfg_check_errors`: the message Main shows on the OSD when
    /// `sanity_check=1`, `None` without errors.
    #[cfg(test)]
    pub fn error_message(&self) -> Option<String> {
        check_errors(&self.errors)
    }

    /// [`Self::error_message`] for the [`Self::value_errors`] only: what
    /// the menus show as errors, the unknown options being listed apart.
    pub fn value_error_message(&self) -> Option<String> {
        check_errors(&self.value_errors)
    }
}

/// `cfg_check_errors` on `errors`.
fn check_errors(errors: &[String]) -> Option<String> {
    if errors.is_empty() {
        return None;
    }
    let mut msg = format!(
        "{} INI Error{}\n---",
        errors.len(),
        if errors.len() > 1 { "s" } else { "" }
    );
    for e in errors {
        msg.push('\n');
        msg.push_str(e);
        msg.push('\n');
    }
    Some(msg)
}

/// `cfg_parse` on the content of an INI file; `None` when the file does
/// not exist (`FileOpen` failed): the defaults.
pub fn parse(data: Option<&[u8]>, ctx: &ParseContext) -> Parsed {
    let mut p = Parser {
        ctx,
        config: Config::defaults(),
        append: [false; INI_VARS.len()],
        errors: Vec::new(),
        unknown_options: Vec::new(),
        value_errors: Vec::new(),
        has_video_sections: false,
        using_video_section: false,
        line: Vec::with_capacity(LINE_SIZE),
    };
    if let Some(data) = data {
        p.ini_parse(data, ctx.vmode.as_deref());
        if p.has_video_sections && !p.using_video_section {
            // second pass to look for section without vrefresh
            p.ini_parse(data, ctx.vmode_no_refresh.as_deref());
        }
    }

    let vga_mode = p.config.str("VGA_MODE").unwrap_or("").to_owned();
    if !vga_mode.is_empty() {
        let is = |s: &str| strcasecmp(vga_mode.as_bytes(), s.as_bytes()) == 0;
        if is("rgb") {
            p.config.set("YPBPR", Value::Uint(0));
        }
        if is("ypbpr") {
            p.config.set("YPBPR", Value::Uint(1));
        }
        if is("svideo") {
            p.config.set("YPBPR", Value::Uint(2));
        }
        if is("cvbs") {
            p.config.set("YPBPR", Value::Uint(3));
        }
        if is("subcarrier") {
            p.config.set("YPBPR", Value::Uint(4));
            p.config.set("COMPOSITE_SYNC", Value::Uint(1));
            p.config.set("FORCED_SCANDOUBLER", Value::Uint(0));
        }
    }

    Parsed {
        config: p.config,
        errors: p.errors,
        has_video_sections: p.has_video_sections,
        using_video_section: p.using_video_section,
        unknown_options: p.unknown_options,
        value_errors: p.value_errors,
    }
}

/// [`parse`] on a file (a missing file is Main's defaults).
pub fn parse_file(path: &Path, ctx: &ParseContext) -> Parsed {
    let data = std::fs::read(path).ok();
    parse(data.as_deref(), ctx)
}

/// The `[section]` names of a file, in order of first appearance
/// (case-insensitive), as `ini_getline` filters them: what a "settings for
/// this core only" menu lists.
pub fn sections(data: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut pos = 0;
    let mut line = Vec::with_capacity(LINE_SIZE);
    loop {
        let eof = getline(data, &mut pos, &mut line);
        if line.first() == Some(&b'[') {
            let body = &line[1..];
            let end = body.iter().position(|&c| c == b']').unwrap_or(body.len());
            let name = ascii(&body[..end]);
            if !out
                .iter()
                .any(|n| strcasecmp(n.as_bytes(), name.as_bytes()) == 0)
            {
                out.push(name);
            }
        }
        if eof {
            break;
        }
    }
    out
}

/// `CHAR_IS_VALID(c) || CHAR_IS_SPACE(c)`: the characters `ini_getline`
/// keeps.
pub fn is_kept_char(c: u8) -> bool {
    is_space(c) || is_valid(c)
}

fn is_valid(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"[]()-+/=#$@_,.!*:~".contains(&c)
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// ASCII bytes (all [`is_kept_char`]) as a string.
fn ascii(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// `strncasecmp` on NUL-terminated strings (the slices end where C's
/// would): `<0`, `0` or `>0`.
fn strncasecmp(a: &[u8], b: &[u8], n: usize) -> i32 {
    for k in 0..n {
        let ca = a.get(k).copied().unwrap_or(0).to_ascii_lowercase();
        let cb = b.get(k).copied().unwrap_or(0).to_ascii_lowercase();
        if ca != cb {
            return i32::from(ca) - i32::from(cb);
        }
        if ca == 0 {
            return 0;
        }
    }
    0
}

/// `strcasecmp`.
fn strcasecmp(a: &[u8], b: &[u8]) -> i32 {
    strncasecmp(a, b, a.len().max(b.len()) + 1)
}

/// `ini_getch`: the next byte, 0 at the end of the file (or on a NUL byte,
/// which therefore ends the file).
fn getch(data: &[u8], pos: &mut usize) -> u8 {
    if *pos >= data.len() {
        return 0;
    }
    let c = data[*pos];
    *pos += 1;
    c
}

/// `ini_getline`: reads one line into `line`; returns whether the file
/// ended.
fn getline(data: &[u8], pos: &mut usize, line: &mut Vec<u8>) -> bool {
    line.clear();
    let mut ignore = false;
    let mut skip = true;
    let mut c;
    loop {
        c = getch(data, pos);
        if c == 0 {
            break;
        }
        if !is_space(c) {
            skip = false;
        }
        if line.len() >= LINE_SIZE - 1 || c == b';' {
            ignore = true;
        }
        if c == b'\n' {
            break;
        }
        if (is_space(c) || is_valid(c)) && !ignore && !skip {
            line.push(c);
        }
    }
    while line.last().is_some_and(|&c| is_space(c)) {
        line.pop();
    }
    c == 0
}

/// A number as `strtoul`/`strtol` read it (base 0): sign, magnitude
/// (saturated), bytes consumed (0 when there is no number).
fn c_strto(s: &[u8]) -> (bool, u64, usize) {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = 10;
    if s.get(i) == Some(&b'0') {
        if s.get(i + 1).is_some_and(|c| c | 0x20 == b'x')
            && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
        {
            base = 16;
            i += 2;
        } else {
            // "0x" without a hex digit reads as "0", stopping at the 'x'
            base = 8;
        }
    }
    let start = i;
    let mut mag: u64 = 0;
    while let Some(d) = s.get(i).and_then(|&c| (c as char).to_digit(base)) {
        mag = mag
            .saturating_mul(u64::from(base))
            .saturating_add(u64::from(d));
        i += 1;
    }
    if i == start {
        return (false, 0, 0);
    }
    (neg, mag, i)
}

/// `strtoul(s, &end, 0)` with a 32-bit `unsigned long` (ARM): value and
/// bytes consumed.
fn strtoul32(s: &[u8]) -> (u32, usize) {
    let (neg, mag, n) = c_strto(s);
    if n == 0 {
        return (0, 0);
    }
    if mag > u64::from(u32::MAX) {
        return (u32::MAX, n);
    }
    let v = mag as u32;
    (if neg { v.wrapping_neg() } else { v }, n)
}

/// `strtol(s, &end, 0)` with a 32-bit `long` (ARM).
fn strtol32(s: &[u8]) -> (i32, usize) {
    let (neg, mag, n) = c_strto(s);
    if n == 0 {
        return (0, 0);
    }
    if neg {
        if mag > 1 << 31 {
            (i32::MIN, n)
        } else {
            ((-(mag as i64)) as i32, n)
        }
    } else if mag > i32::MAX as u64 {
        (i32::MAX, n)
    } else {
        (mag as i32, n)
    }
}

fn starts_with_ci(s: &[u8], prefix: &[u8]) -> bool {
    s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// `strtof(s, &end)` (C locale): value and bytes consumed. Decimal
/// numbers are converted with Rust's correctly rounded parser, like
/// glibc's; hexadecimal ones go through `f64`.
fn strtof(s: &[u8]) -> (f32, usize) {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let sign = |v: f32| if neg { -v } else { v };
    let rest = &s[i..];
    if starts_with_ci(rest, b"inf") {
        let n = if starts_with_ci(rest, b"infinity") {
            8
        } else {
            3
        };
        return (sign(f32::INFINITY), i + n);
    }
    if starts_with_ci(rest, b"nan") {
        let mut n = 3;
        if rest.get(3) == Some(&b'(') {
            let mut k = 4;
            while k < rest.len() && (rest[k].is_ascii_alphanumeric() || rest[k] == b'_') {
                k += 1;
            }
            if rest.get(k) == Some(&b')') {
                n = k + 1;
            }
        }
        return (f32::NAN, i + n);
    }
    if rest.len() >= 2 && rest[0] == b'0' && rest[1] | 0x20 == b'x' {
        if let Some((v, n)) = hex_float(&rest[2..]) {
            return (sign(v), i + 2 + n);
        }
        return (sign(0.0), i + 1);
    }
    let mut j = 0;
    let mut digits = 0;
    while j < rest.len() && rest[j].is_ascii_digit() {
        j += 1;
        digits += 1;
    }
    if j < rest.len() && rest[j] == b'.' {
        j += 1;
        while j < rest.len() && rest[j].is_ascii_digit() {
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return (0.0, 0);
    }
    if j < rest.len() && rest[j] | 0x20 == b'e' {
        let mut k = j + 1;
        if k < rest.len() && (rest[k] == b'+' || rest[k] == b'-') {
            k += 1;
        }
        let exp_digits = k;
        while k < rest.len() && rest[k].is_ascii_digit() {
            k += 1;
        }
        if k > exp_digits {
            j = k;
        }
    }
    let text = std::str::from_utf8(&rest[..j]).unwrap_or("0");
    (sign(text.parse::<f32>().unwrap_or(0.0)), i + j)
}

/// The hexadecimal significand and `p` exponent after `0x`.
fn hex_float(s: &[u8]) -> Option<(f32, usize)> {
    let mut mant: u64 = 0;
    let mut exp: i64 = 0;
    let mut digits = 0;
    let mut j = 0;
    let mut seen_point = false;
    while j < s.len() {
        let c = s[j];
        if c == b'.' && !seen_point {
            seen_point = true;
        } else if let Some(d) = (c as char).to_digit(16) {
            digits += 1;
            if mant >> 56 == 0 {
                mant = (mant << 4) | u64::from(d);
                if seen_point {
                    exp -= 4;
                }
            } else if !seen_point {
                exp += 4;
            }
        } else {
            break;
        }
        j += 1;
    }
    if digits == 0 {
        return None;
    }
    if j < s.len() && s[j] | 0x20 == b'p' {
        let mut k = j + 1;
        let mut eneg = false;
        if k < s.len() && (s[k] == b'+' || s[k] == b'-') {
            eneg = s[k] == b'-';
            k += 1;
        }
        let start = k;
        let mut e: i64 = 0;
        while k < s.len() && s[k].is_ascii_digit() {
            e = (e * 10 + i64::from(s[k] - b'0')).min(100_000);
            k += 1;
        }
        if k > start {
            exp += if eneg { -e } else { e };
            j = k;
        }
    }
    let v = (mant as f64) * 2f64.powi(exp.clamp(-2000, 2000) as i32);
    Some((v as f32, j))
}

/// `ini_parse_numeric`'s result.
enum Num {
    U(u32),
    I(i32),
    F(f32),
}

struct Parser<'a> {
    ctx: &'a ParseContext,
    config: Config,
    /// `var_array_append`.
    append: [bool; INI_VARS.len()],
    errors: Vec<String>,
    unknown_options: Vec<String>,
    value_errors: Vec<String>,
    has_video_sections: bool,
    using_video_section: bool,
    line: Vec<u8>,
}

impl Parser<'_> {
    /// `cfg_error`. `unknown`: the option of an "unknown option" error,
    /// listed in [`Parsed::unknown_options`]; the other errors also go to
    /// [`Parsed::value_errors`].
    fn error(&mut self, mut msg: String, unknown: Option<String>) {
        msg.truncate(ERRORS_STRLEN - 1);
        match unknown {
            Some(name) => {
                if !self
                    .unknown_options
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&name))
                {
                    self.unknown_options.push(name);
                }
            }
            None if self.value_errors.len() < ERRORS_MAX => self.value_errors.push(msg.clone()),
            None => {}
        }
        if self.errors.len() >= ERRORS_MAX {
            return;
        }
        log::debug!("MiSTer.ini: ERROR CFG: {msg}");
        self.errors.push(msg);
    }

    /// `ini_parse` (the file is already open).
    fn ini_parse(&mut self, data: &[u8], vmode: Option<&str>) {
        let mut section = false;
        let mut pos = 0;
        let mut line = std::mem::take(&mut self.line);
        loop {
            // get line
            let eof = getline(data, &mut pos, &mut line);

            if line.first() == Some(&b'[') {
                // if first char in line is INI_SECTION_START, get section
                section = self.get_section(&line, vmode);
                if section {
                    self.append = [false; INI_VARS.len()];
                }
            } else if line.first() == Some(&b'+') && !section {
                section = self.get_section(&line, vmode);
                if section {
                    self.append = [false; INI_VARS.len()];
                }
            } else if section {
                // otherwise this is a variable, get it
                self.parse_var(&line);
            }

            // if end of file, stop
            if eof {
                break;
            }
        }
        self.line = line;
    }

    /// `ini_get_section`.
    fn get_section(&mut self, line: &[u8], vmode: Option<&str>) -> bool {
        match section_match(&line[1..], self.ctx, vmode) {
            SectionMatch::Yes => true,
            SectionMatch::No => false,
            SectionMatch::Video(matched) => {
                self.has_video_sections = true;
                if matched {
                    self.using_video_section = true;
                }
                matched
            }
        }
    }

    /// `ini_parse_var`.
    fn parse_var(&mut self, buf: &[u8]) {
        // find var
        let mut i = 0;
        loop {
            if i == buf.len() {
                return;
            }
            if buf[i] == b'=' || is_space(buf[i]) {
                break;
            }
            i += 1;
        }
        let name = &buf[..i];

        // parse var
        let Some(var_id) = INI_VARS
            .iter()
            .rposition(|v| strcasecmp(name, v.name.as_bytes()) == 0)
        else {
            let name = ascii(name);
            self.error(format!("{name}: unknown option"), Some(name));
            return;
        };

        // get data
        i += 1;
        while i < buf.len() && (buf[i] == b'=' || is_space(buf[i])) {
            i += 1;
        }
        let text = &buf[i.min(buf.len())..];
        let var = &INI_VARS[var_id];

        match var.ty {
            VarType::Str => {
                let keep = text.len().min((var.max - 1).max(0) as usize);
                self.config.values[var_id] = Value::Str(ascii(&text[..keep]));
            }
            VarType::StrArr => {
                let (count, item_sz) = (var.min as usize, var.max as usize);
                let restart = !self.append[var_id];
                self.append[var_id] = true;
                if let Value::StrList(list) = &mut self.config.values[var_id] {
                    if restart {
                        list.clear();
                    }
                    // the first empty item takes it: writing "" changes nothing
                    if !text.is_empty() && list.len() < count {
                        list.push(ascii(&text[..text.len().min(item_sz - 1)]));
                    }
                }
            }
            VarType::Uint32Arr | VarType::Hex32Arr => {
                let restart = !self.append[var_id];
                self.append[var_id] = true;
                let v = match self.parse_numeric(var, text) {
                    Num::U(v) => v,
                    _ => 0,
                };
                if let Value::UintList(list) = &mut self.config.values[var_id] {
                    if restart {
                        list.clear();
                    }
                    if list.len() < ARRAY_CAPACITY {
                        list.push(v);
                    } else {
                        // Main writes past its array here
                        log::warn!("MiSTer.ini: too many {} values", var.name);
                    }
                }
            }
            _ => {
                self.config.values[var_id] = match self.parse_numeric(var, text) {
                    Num::U(v) => Value::Uint(v),
                    Num::I(v) => Value::Int(v),
                    Num::F(v) => Value::Float(v),
                };
            }
        }
    }

    /// `ini_parse_numeric`.
    fn parse_numeric(&mut self, var: &IniVar, text: &[u8]) -> Num {
        let (num, error) = parse_numeric(var, text);
        if let Some(error) = error {
            self.error(
                format!("{}: '{}' {}", var.name, ascii(text), error.text()),
                None,
            );
        }
        num
    }
}

/// The error `ini_parse_numeric` reports for a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumericError {
    NotANumber,
    OutOfRange,
    InvalidFormat,
}

impl NumericError {
    /// Main's wording.
    pub fn text(self) -> &'static str {
        match self {
            NumericError::NotANumber => "not a number",
            NumericError::OutOfRange => "out of range",
            NumericError::InvalidFormat => "invalid format",
        }
    }
}

/// `ini_parse_numeric` without the error list: the (clamped) value and
/// the error Main would report, in Main's order of precedence.
fn parse_numeric(var: &IniVar, text: &[u8]) -> (Num, Option<NumericError>) {
    let mut out_of_range = true;
    let invalid_format = var.ty.is_hex() && strncasecmp(text, b"0x", 2) != 0;
    let (num, used) = match var.ty {
        VarType::Int16 | VarType::Int32 => {
            let (mut v, used) = strtol32(text);
            if i64::from(v) < var.min {
                v = var.min as i32;
            } else if i64::from(v) > var.max {
                v = var.max as i32;
            } else {
                out_of_range = false;
            }
            (Num::I(v), used)
        }
        VarType::Float => {
            let (mut v, used) = strtof(text);
            if v < var.min as f32 {
                v = var.min as f32;
            } else if v > var.max as f32 {
                v = var.max as f32;
            } else {
                out_of_range = false;
            }
            (Num::F(v), used)
        }
        _ => {
            let (mut v, used) = strtoul32(text);
            if i64::from(v) < var.min {
                v = var.min as u32;
            } else if i64::from(v) > var.max {
                v = var.max as u32;
            } else {
                out_of_range = false;
            }
            (Num::U(v), used)
        }
    };

    let error = if used < text.len() {
        Some(NumericError::NotANumber)
    } else if out_of_range {
        Some(NumericError::OutOfRange)
    } else if invalid_format {
        Some(NumericError::InvalidFormat)
    } else {
        None
    };
    (num, error)
}

/// What `ini_get_section` decides for a section line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionMatch {
    /// `[MiSTer]`, `[arcade]`, `[arcade_vertical]`, the core.
    Yes,
    No,
    /// A `[video=...]` section; whether it is the output mode.
    Video(bool),
}

/// `ini_get_section` on the text after the section start marker (`[` or
/// the include marker `+`).
fn section_match(buf: &[u8], ctx: &ParseContext, vmode: Option<&str>) -> SectionMatch {
    let mut wc_pos = None;
    let mut eq_pos = None;
    // get section stop marker
    let mut i = 0;
    while i < buf.len() {
        if buf[i] == b']' {
            break;
        }
        if buf[i] == b'*' {
            wc_pos = Some(i);
        }
        if buf[i] == b'=' {
            eq_pos = Some(i);
        }
        i += 1;
    }
    let name = &buf[..i];
    let core = |core: &str| match wc_pos {
        Some(wc) => strncasecmp(name, core.as_bytes(), wc) == 0,
        None => strcasecmp(name, core.as_bytes()) == 0,
    };

    if strcasecmp(name, b"MiSTer") == 0
        || (ctx.is_arcade && strcasecmp(name, b"arcade") == 0)
        || (ctx.is_vertical && strcasecmp(name, b"arcade_vertical") == 0)
        || core(&ctx.orig_name)
        || core(&ctx.core_name)
    {
        return SectionMatch::Yes;
    } else if let Some(eq) = eq_pos
        && strncasecmp(name, b"video", eq) == 0
    {
        return SectionMatch::Video(
            vmode.is_some_and(|v| strcasecmp(&name[eq + 1..], v.as_bytes()) == 0),
        );
    }
    SectionMatch::No
}

/// Alternatives kept from the root directory (`cfg_scan_dir("", 1, 3)`).
const ALT_ROOT_MAX: usize = 3;
/// Every alternative Main lists (`CFG_ALT_MAX`).
const ALT_MAX: usize = 64;
/// The folder of the other alternatives (`CFG_INI_DIR`).
const ALT_DIR: &str = "INI";
/// Longest name Main keeps (`cfg_alt_names[..][128]`, NUL included).
const ALT_NAME_SIZE: usize = 128;

/// The alternative INI files of a root directory, as `cfg_get_name`
/// finds them (`cfg_scan_names`): 1 to 3 are the first three
/// `MiSTer_*.ini` files of the root by name, 4 and more the `*.ini`
/// files of its `INI` folder, by name too.
///
/// A Main older than `MiSTer_20261203` has no `INI` folder and keeps the
/// first three names in directory order, then sorts them: the same three
/// unless the root holds more, so the installed Main's version is only
/// looked up in the cases where the two differ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AltInis {
    /// The names of alternatives 1, 2...; the first three may be empty.
    names: Vec<String>,
}

/// Longest name an older Main keeps (`names[i]`, `snprintf(.., 64, ..)`).
const OLD_ALT_NAME_MAX: usize = 63;

/// A directory entry: its name, and whether it is a directory.
type AltEntry = (Vec<u8>, bool);

impl AltInis {
    /// Reads `dir` (Main's `getRootDir()`) by the installed Main's rules.
    pub fn scan(dir: &Path) -> io::Result<Self> {
        Self::scan_for(dir, || {
            crate::app::mister::launcher::main_ignores_mgl_options(
                crate::app::mister::launcher::installed_main_version().as_deref(),
            )
        })
    }

    /// [`Self::scan`]; `old_main` tells whether Main predates the `INI`
    /// folder (asked only when that changes the list).
    fn scan_for(dir: &Path, old_main: impl FnOnce() -> bool) -> io::Result<Self> {
        let entries = |dir: &Path| -> io::Result<Vec<AltEntry>> {
            use std::os::unix::ffi::OsStrExt;
            Ok(std::fs::read_dir(dir)?
                .flatten()
                .map(|e| {
                    let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
                    (e.file_name().as_bytes().to_vec(), is_dir)
                })
                .collect())
        };
        let root = entries(dir)?;
        let folder = entries(&dir.join(ALT_DIR)).unwrap_or_default();
        Ok(Self::from_entries(root, folder, old_main))
    }

    /// From the entries of the root and of its `INI` folder, in `readdir`
    /// order.
    fn from_entries(
        root: Vec<AltEntry>,
        folder: Vec<AltEntry>,
        old_main: impl FnOnce() -> bool,
    ) -> Self {
        let is_ini = |n: &[u8]| n.len() >= 5 && strcasecmp(&n[n.len() - 4..], b".ini") == 0;
        let mut root: Vec<AltEntry> = root
            .into_iter()
            .filter(|(n, _)| is_ini(n) && strncasecmp(n, b"MiSTer_", 7) == 0)
            .collect();
        let mut folder: Vec<Vec<u8>> = folder
            .into_iter()
            .filter(|(n, dir)| !dir && is_ini(n) && n[0] != b'.')
            .map(|(n, _)| [ALT_DIR.as_bytes(), b"/", &n].concat())
            .filter(|n| n.len() < ALT_NAME_SIZE)
            .collect();
        let differs = root.len() > ALT_ROOT_MAX
            || !folder.is_empty()
            || root
                .iter()
                .any(|(n, dir)| *dir || n.len() > OLD_ALT_NAME_MAX);
        if differs && old_main() {
            root.truncate(ALT_ROOT_MAX);
            for (name, _) in &mut root {
                name.truncate(OLD_ALT_NAME_MAX);
            }
            folder.clear();
        } else {
            root.retain(|(n, dir)| !dir && n.len() < ALT_NAME_SIZE);
        }
        let by_name = |a: &[u8], b: &[u8]| strcasecmp(a, b).cmp(&0);
        root.sort_by(|a, b| by_name(&a.0, &b.0));
        folder.sort_by(|a, b| by_name(a, b));
        folder.truncate(ALT_MAX - ALT_ROOT_MAX);
        let mut names: Vec<String> = root
            .into_iter()
            .map(|(n, _)| String::from_utf8_lossy(&n).into_owned())
            .take(ALT_ROOT_MAX)
            .collect();
        if !folder.is_empty() {
            names.resize(ALT_ROOT_MAX, String::new());
            names.extend(
                folder
                    .iter()
                    .map(|n| String::from_utf8_lossy(n).into_owned()),
            );
        }
        Self { names }
    }

    /// `cfg_get_count()`: the selections, `MiSTer.ini` (0) included.
    pub fn count(&self) -> u8 {
        u8::try_from(self.names.len() + 1).unwrap_or(u8::MAX)
    }

    /// `cfg_get_name(alt)`: `MiSTer.ini` for 0, else the alternative file,
    /// relative to the root (empty when there is none).
    pub fn name(&self, alt: u8) -> &str {
        match alt {
            0 => INI_NAME,
            n => self
                .names
                .get(usize::from(n) - 1)
                .map_or("", String::as_str),
        }
    }

    /// The INI file Main reads for `alt` in `root_dir`; `None` when that
    /// alternative does not exist.
    pub fn path(&self, root_dir: &Path, alt: u8) -> Option<PathBuf> {
        let name = self.name(alt);
        (!name.is_empty()).then(|| root_dir.join(name))
    }

    /// The name Main's Config list shows (`ini_display_name`): `Main`, or
    /// the file's name without its folder, `MiSTer_` and extension.
    pub fn display_name(&self, alt: u8) -> &str {
        if alt == 0 {
            return "Main";
        }
        let name = self.name(alt);
        let base = name.rsplit('/').next().unwrap_or(name);
        let short = match base.get(..6) {
            Some(p) if p.eq_ignore_ascii_case("MiSTer") => &base[6..],
            _ => base,
        };
        let short = short.rfind('.').map_or(short, |dot| &short[..dot]);
        short.strip_prefix('_').unwrap_or(short)
    }
}

/// Physical address of the page holding Main's INI selection.
const ALTCFG_PAGE: u64 = 0x1FFF_F000;
/// Offset of the selection in that page (`0x1FFFFF04`).
const ALTCFG_OFFSET: usize = 0xF04;

/// The bytes before the selection, telling it was written.
const ALTCFG_MAGIC: [u8; 3] = [0x34, 0x99, 0xBA];

/// Maps the page of Main's INI selection (Main's `shmem_map`).
fn map_altcfg(dev_mem: &Path, writable: bool) -> io::Result<crate::core::sys::mmap::DeviceMap> {
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(writable)
        .custom_flags(libc::O_SYNC | libc::O_CLOEXEC)
        .open(dev_mem)?;
    crate::core::sys::mmap::DeviceMap::map(&file, 0x1000, ALTCFG_PAGE, writable)
}

/// `altcfg()` (`user_io.cpp`): the INI the user selected in the menu
/// core's OSD (0 = `MiSTer.ini`), kept in reserved memory at `0x1FFFFF04`
/// as `34 99 BA <alt>`; 0 when the magic is missing. `dev_mem` is
/// `/dev/mem` (any file in tests). Mapped read-only, like Main's
/// `shmem_map` but without write access.
///
/// # Errors
///
/// The memory cannot be opened or mapped.
pub fn read_altcfg(dev_mem: &Path) -> io::Result<u8> {
    // one page, read-only, unmapped before returning
    let map = map_altcfg(dev_mem, false)?;
    let bytes: [u8; 4] = std::array::from_fn(|i| map.read_volatile(ALTCFG_OFFSET + i));
    drop(map);
    Ok(if bytes[..3] == ALTCFG_MAGIC {
        bytes[3]
    } else {
        0
    })
}

/// `altcfg(alt)`: selects the INI `alt` as Main's OSD does, in reserved
/// memory only (no file changes). Main reads it at its next start (every
/// core load); it is lost when the power goes, like a choice made in
/// Main's OSD. The four bytes are one aligned word, stored at once.
///
/// # Errors
///
/// The memory cannot be opened or mapped for writing.
pub fn write_altcfg(dev_mem: &Path, alt: u8) -> io::Result<()> {
    let [a, b, c] = ALTCFG_MAGIC;
    map_altcfg(dev_mem, true)?
        .write_u32_volatile(ALTCFG_OFFSET, u32::from_ne_bytes([a, b, c, alt]));
    Ok(())
}

/// The path of the INI Main reads in its root directory `root`:
/// `MiSTer.ini`, or the alternative selected in its OSD ([`read_altcfg`]
/// on `/dev/mem` of `roots`); `None` when the selected alternative is
/// gone. Reads `/dev/mem` (one page) and, with an alternative selected,
/// lists `root`.
#[must_use]
pub fn main_ini_path(roots: &super::Roots, root: &Path) -> Option<PathBuf> {
    let alt = read_altcfg(&roots.map("/dev/mem")).unwrap_or(0);
    if alt == 0 {
        Some(root.join(INI_NAME))
    } else {
        AltInis::scan(root).ok()?.path(root, alt)
    }
}

/// The INI Main reads in its root directory `root` (`getRootDir()`):
/// `MiSTer.ini`, or the alternative selected in its OSD ([`read_altcfg`]
/// on `/dev/mem` of `roots`), parsed in the menu core's context. `None`
/// when the selected alternative is gone or the file cannot be read.
/// Reads `/dev/mem` (one page), the file (about 20 KB) and, with an
/// alternative selected, lists `root`.
pub fn main_config(roots: &super::Roots, root: &Path) -> Option<Config> {
    let data = std::fs::read(main_ini_path(roots, root)?).ok()?;
    Some(parse(Some(&data), &ParseContext::menu(None)).config)
}

// ---------------------------------------------------------------------
// Writer side (wave 2): validation, the format-preserving editor, the
// options the menus show.

/// The section every core reads (`[MiSTer]`).
pub const MAIN_SECTION: &str = "MiSTer";

/// The file Main reads when no alternative INI is selected.
pub const INI_NAME: &str = "MiSTer.ini";
/// The example Main_MiSTer's distribution ships next to it; a missing
/// `MiSTer.ini` starts from it, as `ini_settings.sh` does.
pub const EXAMPLE_INI_NAME: &str = "MiSTer_example.ini";
/// Suffix of the one backup kept (`MiSTer.ini.bak`, the Scripts'
/// convention).
pub const BACKUP_SUFFIX: &str = ".bak";

/// Why a write to `MiSTer.ini` was refused.
#[derive(Debug)]
pub enum IniError {
    /// Not an option of [`INI_VARS`]: Main would report "unknown option".
    UnknownOption(String),
    /// The value would make Main report an error, change it (dropped
    /// characters, truncation, clamping), or is not a sensible value.
    InvalidValue {
        name: &'static str,
        value: String,
        reason: String,
    },
    /// A list option given to a scalar setter, or the reverse.
    WrongKind {
        name: &'static str,
        list: bool,
    },
    /// A section name Main cannot match as written.
    InvalidSection(String),
    /// A value MiSTerStation refuses because it would hide its own screen
    /// (`fb_terminal=0`).
    Protected {
        name: &'static str,
        reason: &'static str,
    },
    /// The file contains a NUL byte: Main stops reading there, the editor
    /// does not touch it.
    NulByte,
    /// The file changed on disk since it was loaded (a script, Update_All,
    /// another editor): reload and apply the change again.
    Conflict(PathBuf),
    Io {
        context: String,
        source: io::Error,
    },
}

impl std::fmt::Display for IniError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IniError::UnknownOption(n) => write!(f, "{n}: unknown option"),
            IniError::InvalidValue {
                name,
                value,
                reason,
            } => write!(f, "{name}: '{value}' {reason}"),
            IniError::WrongKind { name, list: true } => write!(f, "{name} is a list option"),
            IniError::WrongKind { name, list: false } => write!(f, "{name} is not a list option"),
            IniError::InvalidSection(s) => write!(f, "invalid section name '{s}'"),
            IniError::Protected { name, reason } => write!(f, "{name}: {reason}"),
            IniError::NulByte => f.write_str("the file contains a NUL byte"),
            IniError::Conflict(p) => write!(f, "{} changed on disk", p.display()),
            IniError::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for IniError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            IniError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Whether an option holds a list (repeated lines that append).
pub fn is_list(var: &IniVar) -> bool {
    matches!(
        var.ty,
        VarType::StrArr | VarType::Uint32Arr | VarType::Hex32Arr
    )
}

/// Longest `STRING` value Main keeps for `var` (`snprintf(var, sizeof -
/// 1, ...)`), or the item size of a `STRINGARR`.
fn kept_len(var: &IniVar) -> usize {
    (var.max - 1).max(0) as usize
}

/// Checks one value (one line's worth for a list) of option `name` as
/// Main would parse it, and returns the option's index in [`INI_VARS`].
///
/// Accepted values are those Main reads back exactly, without an error:
/// only the characters `ini_getline` keeps, no leading separator (`=`,
/// space) or trailing space, no `;`, at most the length Main keeps
/// (`STRING` size, 1023-character line), numbers that `ini_parse_numeric`
/// reads whole and in range (`0x` for `HEX*`). Stricter than Main on
/// purpose: empty numbers (Main reads 0), non-finite floats and empty list
/// items (ignored by Main) are refused. `fb_terminal=0` is refused: it
/// would hide MiSTerStation's own screen. `video_mode`, `video_mode_ntsc`
/// and `video_mode_pal` must also be modes Main uses ([`check_video_mode`]).
pub fn validate(name: &str, value: &str) -> Result<usize, IniError> {
    let index = find_var(name).ok_or_else(|| IniError::UnknownOption(name.to_owned()))?;
    let var = &INI_VARS[index];
    let bad = |reason: String| IniError::InvalidValue {
        name: var.name,
        value: value.to_owned(),
        reason,
    };
    if let Some(c) = value
        .chars()
        .find(|&c| !c.is_ascii() || !is_kept_char(c as u8))
    {
        return Err(bad(format!("contains '{c}', which Main drops")));
    }
    let bytes = value.as_bytes();
    if bytes.first().is_some_and(|&c| c == b'=' || is_space(c)) {
        return Err(bad("starts with a separator".into()));
    }
    if bytes.last().is_some_and(|&c| is_space(c)) {
        return Err(bad("ends with a space".into()));
    }
    // "name=value" must fit in the 1023 characters of a line
    if var.name.len() + 1 + bytes.len() > LINE_SIZE - 1 {
        return Err(bad(format!(
            "is too long (lines keep {} characters)",
            LINE_SIZE - 1
        )));
    }
    match var.ty {
        VarType::Str | VarType::StrArr => {
            if bytes.len() > kept_len(var) {
                return Err(bad(format!(
                    "is too long (Main keeps {} characters)",
                    kept_len(var)
                )));
            }
            if var.ty == VarType::StrArr && bytes.is_empty() {
                return Err(bad("is empty (Main ignores empty items)".into()));
            }
            if matches!(
                var.name,
                "VIDEO_MODE" | "VIDEO_MODE_NTSC" | "VIDEO_MODE_PAL"
            ) {
                check_video_mode(value).map_err(bad)?;
            }
        }
        _ => {
            if bytes.is_empty() {
                return Err(bad("is empty".into()));
            }
            let (num, error) = parse_numeric(var, bytes);
            if let Some(error) = error {
                return Err(bad(error.text().into()));
            }
            if let Num::F(v) = num
                && !v.is_finite()
            {
                return Err(bad("is not a finite number".into()));
            }
            if var.name == "FB_TERMINAL" && matches!(num, Num::U(0)) {
                return Err(IniError::Protected {
                    name: var.name,
                    reason: "0 turns off the Linux framebuffer MiSTerStation draws in",
                });
            }
        }
    }
    Ok(index)
}

/// `VMODES_NUM`: the preset modes a one-number `video_mode` selects
/// (`vmodes` in `video.cpp`, 0 `1280x720@60` to 14 `2560x1440@60`).
pub const VIDEO_MODE_PRESETS: u32 = 15;

/// Most `video_mode` tokens Main reads (`str_tokenize(.., 32)`).
const VIDEO_MODE_TOKENS: usize = 32;

/// A `video_mode` value as `parse_custom_video_mode` classifies it
/// (`video.cpp`): the comma-separated tokens (`strtok_r`: empty ones
/// dropped, 32 at most), the leading ones read whole by `strtoul(.., 0)`,
/// a third one read by `strtod` after two numbers, then flags (`+hsync`,
/// `-hsync`, `+vsync`, `-vsync`, `cvt`, `cvtrb`, `pr`, any case). One
/// number is a preset, three a calculated (CVT) mode, 9 or 11 a modeline,
/// 21 and more raw timings and PLL values. Empty means Main's default.
///
/// `Err` says why the value would not give the mode written:
/// * what Main rejects ("Invalid video_mode", then its default mode): an
///   unknown flag, another number of values;
/// * stricter than Main on purpose: a preset past the table (Main uses
///   preset 0 without a word), a calculated mode with a zero size or a
///   refresh rate that is not a positive finite number (Main computes
///   timings from it anyway).
pub fn check_video_mode(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    let tokens: Vec<&str> = text
        .split(',')
        .filter(|t| !t.is_empty())
        .take(VIDEO_MODE_TOKENS)
        .collect();
    let mut values = Vec::with_capacity(tokens.len());
    for t in &tokens {
        let (v, used) = strtoul32(t.as_bytes());
        if used != t.len() {
            break;
        }
        values.push(v);
    }
    let mut cnt = values.len();
    let mut refresh = None;
    if cnt == 2 && tokens.len() > 2 {
        let t = tokens[2].trim_start();
        if !t.is_empty()
            && let Ok(f) = t.parse::<f64>()
        {
            refresh = Some(f);
            cnt = 3;
        }
    }
    const FLAGS: [&str; 7] = ["+hsync", "-hsync", "+vsync", "-vsync", "cvt", "cvtrb", "pr"];
    if let Some(flag) = tokens[cnt.min(tokens.len())..]
        .iter()
        .find(|t| !FLAGS.iter().any(|f| t.eq_ignore_ascii_case(f)))
    {
        return Err(format!("has the unknown flag '{flag}'"));
    }
    match cnt {
        1 if values[0] < VIDEO_MODE_PRESETS => Ok(()),
        1 => Err(format!(
            "is preset {}: Main has presets 0 to {} (it would use 0)",
            values[0],
            VIDEO_MODE_PRESETS - 1
        )),
        3 => {
            let refresh = refresh.unwrap_or_else(|| f64::from(values[2]));
            if values[0] == 0 || values[1] == 0 {
                Err("has a zero width or height".into())
            } else if !(refresh.is_finite() && refresh > 0.0) {
                Err("has no positive refresh rate".into())
            } else {
                Ok(())
            }
        }
        9 | 11 => Ok(()),
        n if n >= 21 => Ok(()),
        n => Err(format!(
            "has {n} numbers: Main takes 1 (a preset), 3 (width, height, refresh), 9 or 11 (a modeline), 21 or more"
        )),
    }
}

/// Checks a section name for [`IniDocument`] targets: what Main can match
/// once written as `[name]` (kept characters only, no `[`/`]`, no
/// leading or trailing space). `*` (wildcard) and `video=<mode>` names
/// are allowed.
pub fn validate_section(name: &str) -> Result<(), IniError> {
    let b = name.as_bytes();
    let ok = !b.is_empty()
        && b.len() < LINE_SIZE - 3
        && b.iter().all(|&c| is_kept_char(c) && c != b'[' && c != b']')
        && !is_space(b[0])
        && !is_space(b[b.len() - 1]);
    if ok {
        Ok(())
    } else {
        Err(IniError::InvalidSection(name.to_owned()))
    }
}

/// One line as `ini_getline` keeps it, with the position in the raw line
/// of each kept byte.
fn filter_line(raw: &[u8], out: &mut Vec<u8>, map: &mut Vec<usize>) {
    out.clear();
    map.clear();
    let mut ignore = false;
    let mut skip = true;
    for (i, &c) in raw.iter().enumerate() {
        if c == b'\n' {
            break;
        }
        if !is_space(c) {
            skip = false;
        }
        if out.len() >= LINE_SIZE - 1 || c == b';' {
            ignore = true;
        }
        if (is_space(c) || is_valid(c)) && !ignore && !skip {
            out.push(c);
            map.push(i);
        }
    }
    while out.last().is_some_and(|&c| is_space(c)) {
        out.pop();
        map.pop();
    }
}

/// What a filtered line is to Main.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    /// `[name...`: the name ends at `]` or at the end of the line.
    Header { name_end: usize },
    /// `name=value` or `name value` (`ini_parse_var`): the name is
    /// `[..name_end]`, the value `[value_start..]`.
    Assign { name_end: usize, value_start: usize },
    /// Blank, comment, `+include`, or text without a separator.
    Other,
}

fn classify(filtered: &[u8]) -> LineKind {
    match filtered.first() {
        None | Some(b'+') => LineKind::Other,
        Some(b'[') => LineKind::Header {
            name_end: filtered[1..]
                .iter()
                .position(|&c| c == b']')
                .map_or(filtered.len(), |p| p + 1),
        },
        Some(_) => {
            let Some(name_end) = filtered.iter().position(|&c| c == b'=' || is_space(c)) else {
                return LineKind::Other;
            };
            let mut value_start = name_end + 1;
            while value_start < filtered.len()
                && (filtered[value_start] == b'=' || is_space(filtered[value_start]))
            {
                value_start += 1;
            }
            LineKind::Assign {
                name_end,
                value_start,
            }
        }
    }
}

/// Length of a raw line's terminator (`\n`, `\r\n` or none).
fn eol_len(raw: &[u8]) -> usize {
    if raw.ends_with(b"\r\n") {
        2
    } else if raw.ends_with(b"\n") {
        1
    } else {
        0
    }
}

/// `raw` with its value (after the separators, up to the comment or the
/// end of the line) replaced by `value`. A comment aligned with spaces
/// keeps its column when the value length changes (`shift`: columns removed
/// before the value, kept on the comment). `None` when the line is
/// not an assignment.
fn replace_value(raw: &[u8], value: &[u8], shift: usize) -> Option<Vec<u8>> {
    let (mut filtered, mut map) = (Vec::new(), Vec::new());
    filter_line(raw, &mut filtered, &mut map);
    let LineKind::Assign { value_start, .. } = classify(&filtered) else {
        return None;
    };
    // value_start >= 1: there is at least one separator before it
    let mut start = map[value_start - 1] + 1;
    let body_end = raw.len() - eol_len(raw);
    while start < body_end && is_space(raw[start]) {
        start += 1;
    }
    let comment = raw[start..body_end]
        .iter()
        .position(|&c| c == b';')
        .map(|p| start + p);
    let mut end = comment.unwrap_or(body_end);
    while end > start && is_space(raw[end - 1]) {
        end -= 1;
    }
    let mut out = Vec::with_capacity(raw.len() + value.len());
    out.extend_from_slice(&raw[..start]);
    out.extend_from_slice(value);
    match comment {
        Some(c) if c > end && raw[end..c].iter().all(|&b| b == b' ') => {
            let column = c - start + shift;
            let pad = column.saturating_sub(value.len()).max(1);
            out.extend(std::iter::repeat_n(b' ', pad));
            out.extend_from_slice(&raw[c..]);
        }
        _ => out.extend_from_slice(&raw[end..]),
    }
    Some(out)
}

/// A block of lines: a section header and the lines up to the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Block {
    /// The header line; `None` for the lines before the first section.
    header: Option<usize>,
    /// The section name (bytes between `[` and `]`).
    name: Vec<u8>,
    /// The lines after the header, `start..end`.
    start: usize,
    end: usize,
}

/// `MiSTer.ini` as text, edited without reformatting: comments, blank
/// lines, ordering, unknown options and line endings stay as they are,
/// and only the lines an operation targets change.
///
/// Lines are classified exactly as Main's `ini_getline` filters them, so a
/// line the editor sees as `name=value` is the line Main parses. Sections
/// are matched by name, case-insensitively, like Main; a name can appear
/// in several blocks (`[MiSTer]` twice), which Main reads in order.
///
/// Limitation: `+name` lines (Main starts a section from them only when
/// it is outside a matching one, which depends on the running core) are
/// kept as plain lines and never targeted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniDocument {
    /// The lines, each with its terminator (the last may have none).
    lines: Vec<Vec<u8>>,
    /// Line terminator for inserted lines: `\r\n` when the file's first
    /// line uses it.
    crlf: bool,
}

impl IniDocument {
    /// An empty document (a missing file).
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            crlf: false,
        }
    }

    /// Splits `data` into lines. Refuses a NUL byte: Main stops reading
    /// the file there, so lines after it would be edited for nothing.
    pub fn from_bytes(data: &[u8]) -> Result<Self, IniError> {
        if data.contains(&0) {
            return Err(IniError::NulByte);
        }
        let lines: Vec<Vec<u8>> = data
            .split_inclusive(|&c| c == b'\n')
            .map(<[u8]>::to_vec)
            .collect();
        let crlf = lines.first().is_some_and(|l| l.ends_with(b"\r\n"));
        Ok(Self { lines, crlf })
    }

    /// The document as bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.lines.concat()
    }

    fn eol(&self) -> &'static [u8] {
        if self.crlf { b"\r\n" } else { b"\n" }
    }

    fn blocks(&self) -> Vec<Block> {
        let mut blocks = vec![Block {
            header: None,
            name: Vec::new(),
            start: 0,
            end: 0,
        }];
        let (mut f, mut m) = (Vec::new(), Vec::new());
        for (i, raw) in self.lines.iter().enumerate() {
            filter_line(raw, &mut f, &mut m);
            if let LineKind::Header { name_end } = classify(&f) {
                blocks.last_mut().expect("never empty").end = i;
                blocks.push(Block {
                    header: Some(i),
                    name: f[1..name_end].to_vec(),
                    start: i + 1,
                    end: i + 1,
                });
            }
        }
        blocks.last_mut().expect("never empty").end = self.lines.len();
        blocks
    }

    /// The blocks of `section` (case-insensitive), in file order.
    fn section_blocks(&self, section: &str) -> Vec<Block> {
        self.blocks()
            .into_iter()
            .filter(|b| b.header.is_some() && strcasecmp(&b.name, section.as_bytes()) == 0)
            .collect()
    }

    /// The lines of `lines` assigning option `name`.
    fn assignments(&self, lines: std::ops::Range<usize>, name: &str) -> Vec<usize> {
        let (mut f, mut m) = (Vec::new(), Vec::new());
        lines
            .filter(|&i| {
                filter_line(&self.lines[i], &mut f, &mut m);
                matches!(classify(&f), LineKind::Assign { name_end, .. }
                    if strcasecmp(&f[..name_end], name.as_bytes()) == 0)
            })
            .collect()
    }

    /// The value of line `i` as Main reads it (after the separators).
    fn line_value(&self, i: usize) -> String {
        let (mut f, mut m) = (Vec::new(), Vec::new());
        filter_line(&self.lines[i], &mut f, &mut m);
        match classify(&f) {
            LineKind::Assign { value_start, .. } => ascii(&f[value_start.min(f.len())..]),
            _ => String::new(),
        }
    }

    /// The section names, in order of first appearance (see
    /// [`sections`]).
    pub fn sections(&self) -> Vec<String> {
        sections(&self.to_bytes())
    }

    /// Whether `[section]` exists.
    #[cfg(test)]
    pub fn has_section(&self, section: &str) -> bool {
        !self.section_blocks(section).is_empty()
    }

    /// The value option `name` has in `section` alone: its last line
    /// there, as Main reads it (before type conversion). `None` when the
    /// section does not set it. For lists, see [`Self::get_list`].
    pub fn get(&self, section: &str, name: &str) -> Option<String> {
        let blocks = self.section_blocks(section);
        let last = blocks
            .iter()
            .flat_map(|b| self.assignments(b.start..b.end, name))
            .next_back()?;
        Some(self.line_value(last))
    }

    /// The items of list option `name` in `section` alone: the lines of
    /// the last block that sets it (each matching section restarts the
    /// list in Main). Empty items are skipped, as Main does for strings.
    pub fn get_list(&self, section: &str, name: &str) -> Vec<String> {
        self.section_blocks(section)
            .iter()
            .rev()
            .map(|b| self.assignments(b.start..b.end, name))
            .find(|lines| !lines.is_empty())
            .unwrap_or_default()
            .into_iter()
            .map(|i| self.line_value(i))
            .filter(|v| !v.is_empty())
            .collect()
    }

    /// Sets option `name` to `value` in `section` (validated with
    /// [`validate`]):
    ///
    /// * the last line setting it in the section gets the new value (its
    ///   indentation, spelling, separator and comment are kept);
    /// * else a commented-out `;name=...` line of the section (the shipped
    ///   file's placeholders) is uncommented with the new value;
    /// * else `name=value` is added after the last content line of the
    ///   section's last block;
    /// * else the section is created: `[MiSTer]` before the first section
    ///   (so every other section still overrides it), any other at the end
    ///   of the file.
    ///
    /// Returns whether the document changed.
    pub fn set(&mut self, section: &str, name: &str, value: &str) -> Result<bool, IniError> {
        validate_section(section)?;
        let index = validate(name, value)?;
        let var = &INI_VARS[index];
        if is_list(var) {
            return Err(IniError::WrongKind {
                name: var.name,
                list: true,
            });
        }
        let before = self.lines.clone();
        let blocks = self.section_blocks(section);
        let last = blocks
            .iter()
            .flat_map(|b| self.assignments(b.start..b.end, name))
            .next_back();
        if let Some(i) = last {
            let new = replace_value(&self.lines[i], value.as_bytes(), 0).expect("an assignment");
            self.lines[i] = new;
        } else if let Some(i) = blocks
            .iter()
            .flat_map(|b| self.commented(b.start..b.end, name))
            .next_back()
        {
            self.uncomment(i, value);
        } else {
            let line = self.new_line(var, value);
            self.insert_in_section(section, &blocks, vec![line]);
        }
        Ok(self.lines != before)
    }

    /// Sets list option `name` in `section` to `values` (each validated):
    /// the lines of the last block that sets it are replaced in place
    /// (extra ones removed, new ones added after them); earlier blocks are
    /// left alone, since Main restarts the list at each matching section.
    /// An empty list is [`Self::unset`]. Returns whether the document
    /// changed.
    pub fn set_list(
        &mut self,
        section: &str,
        name: &str,
        values: &[&str],
    ) -> Result<bool, IniError> {
        validate_section(section)?;
        let index = find_var(name).ok_or_else(|| IniError::UnknownOption(name.to_owned()))?;
        let var = &INI_VARS[index];
        if !is_list(var) {
            return Err(IniError::WrongKind {
                name: var.name,
                list: false,
            });
        }
        let capacity = match var.ty {
            VarType::StrArr => var.min as usize,
            _ => ARRAY_CAPACITY,
        };
        if values.len() > capacity {
            return Err(IniError::InvalidValue {
                name: var.name,
                value: values.join(","),
                reason: format!("has more than {capacity} items"),
            });
        }
        for v in values {
            validate(name, v)?;
        }
        if values.is_empty() {
            return Ok(self.unset(section, name)? > 0);
        }
        let before = self.lines.clone();
        let blocks = self.section_blocks(section);
        let existing = blocks
            .iter()
            .rev()
            .map(|b| self.assignments(b.start..b.end, name))
            .find(|l| !l.is_empty());
        match existing {
            Some(lines) => {
                for (&i, v) in lines.iter().zip(values) {
                    self.lines[i] = replace_value(&self.lines[i], v.as_bytes(), 0).expect("assign");
                }
                let last = *lines.last().expect("not empty");
                if values.len() > lines.len() {
                    let eol = self.eol();
                    if eol_len(&self.lines[last]) == 0 {
                        self.lines[last].extend_from_slice(eol);
                    }
                    let new: Vec<Vec<u8>> = values[lines.len()..]
                        .iter()
                        .map(|v| self.new_line(var, v))
                        .collect();
                    self.lines.splice(last + 1..last + 1, new);
                } else {
                    for &i in lines[values.len()..].iter().rev() {
                        self.lines.remove(i);
                    }
                }
            }
            None => {
                let new = values.iter().map(|v| self.new_line(var, v)).collect();
                self.insert_in_section(section, &blocks, new);
            }
        }
        Ok(self.lines != before)
    }

    /// Removes option `name` from `section` so Main uses its default (or
    /// what an earlier section sets): every line setting it in the section
    /// is commented out (`;name=value`), which a later [`Self::set`]
    /// uncomments. Returns the number of lines commented out.
    pub fn unset(&mut self, section: &str, name: &str) -> Result<usize, IniError> {
        validate_section(section)?;
        find_var(name).ok_or_else(|| IniError::UnknownOption(name.to_owned()))?;
        let lines: Vec<usize> = self
            .section_blocks(section)
            .iter()
            .flat_map(|b| self.assignments(b.start..b.end, name))
            .collect();
        for &i in &lines {
            let raw = &mut self.lines[i];
            let at = raw.iter().position(|&c| !is_space(c)).unwrap_or(0);
            raw.insert(at, b';');
        }
        Ok(lines.len())
    }

    /// Removes the lines setting option `name` to `value` (any case) in
    /// `section`, and a block of the section left with no content line
    /// (its header and blank lines, and the blank line before it), as
    /// Update_All's `mister_ini_del` does; comments keep their block.
    /// Returns whether the document changed.
    ///
    /// # Errors
    ///
    /// [`IniError`] for an invalid section name or an unknown option.
    ///
    /// # Panics
    ///
    /// Never: a block with content lines has a section header.
    pub fn remove_value(
        &mut self,
        section: &str,
        name: &str,
        value: &str,
    ) -> Result<bool, IniError> {
        validate_section(section)?;
        find_var(name).ok_or_else(|| IniError::UnknownOption(name.to_owned()))?;
        let mut drop = vec![false; self.lines.len()];
        let mut removed = false;
        for b in self.section_blocks(section) {
            let lines: Vec<usize> = self
                .assignments(b.start..b.end, name)
                .into_iter()
                .filter(|&i| self.line_value(i).eq_ignore_ascii_case(value))
                .collect();
            if lines.is_empty() {
                continue;
            }
            removed = true;
            for &i in &lines {
                drop[i] = true;
            }
            let empty = (b.start..b.end)
                .all(|i| drop[i] || self.lines[i].iter().all(u8::is_ascii_whitespace));
            if empty {
                let header = b.header.expect("a section block");
                for d in &mut drop[header..b.end] {
                    *d = true;
                }
                if header > 0 && self.lines[header - 1].iter().all(u8::is_ascii_whitespace) {
                    drop[header - 1] = true;
                }
            }
        }
        if !removed {
            return Ok(false);
        }
        let mut i = 0;
        self.lines.retain(|_| {
            i += 1;
            !drop[i - 1]
        });
        Ok(true)
    }

    /// Lines of `range` that are `name` commented out with `;` right
    /// before the name (`;dvi_mode=0`, as the shipped file has them;
    /// `; text` comments are left alone).
    fn commented(&self, range: std::ops::Range<usize>, name: &str) -> Vec<usize> {
        range
            .filter(|&i| {
                let raw = &self.lines[i];
                let start = raw.iter().position(|&c| !is_space(c)).unwrap_or(raw.len());
                let rest = &raw[start..];
                let semis = rest.iter().take_while(|&&c| c == b';').count();
                let rest = &rest[semis..];
                semis > 0
                    && starts_with_ci(rest, name.as_bytes())
                    && rest
                        .get(name.len())
                        .is_some_and(|&c| c == b'=' || is_space(c))
            })
            .collect()
    }

    fn uncomment(&mut self, i: usize, value: &str) {
        let raw = &self.lines[i];
        let start = raw.iter().position(|&c| !is_space(c)).unwrap_or(0);
        let semis = raw[start..].iter().take_while(|&&c| c == b';').count();
        let mut line = raw[..start].to_vec();
        line.extend_from_slice(&raw[start + semis..]);
        self.lines[i] =
            replace_value(&line, value.as_bytes(), semis).expect("a commented assignment");
    }

    fn new_line(&self, var: &IniVar, value: &str) -> Vec<u8> {
        let mut line = var.name.to_ascii_lowercase().into_bytes();
        line.push(b'=');
        line.extend_from_slice(value.as_bytes());
        line.extend_from_slice(self.eol());
        line
    }

    /// Makes sure line `i` ends with a terminator before a line is
    /// inserted after it.
    fn terminate(&mut self, i: usize) {
        if eol_len(&self.lines[i]) == 0 {
            let eol = self.eol();
            self.lines[i].extend_from_slice(eol);
        }
    }

    fn insert_in_section(&mut self, section: &str, blocks: &[Block], new: Vec<Vec<u8>>) {
        if let Some(b) = blocks.last() {
            let header = b.header.expect("a section block");
            let (mut f, mut m) = (Vec::new(), Vec::new());
            let after = (b.start..b.end)
                .rev()
                .find(|&i| {
                    filter_line(&self.lines[i], &mut f, &mut m);
                    !f.is_empty()
                })
                .unwrap_or(header);
            self.terminate(after);
            self.lines.splice(after + 1..after + 1, new);
            return;
        }
        let eol = self.eol();
        let mut header = format!("[{section}]").into_bytes();
        header.extend_from_slice(eol);
        let first_header = self.blocks().get(1).and_then(|b| b.header);
        match first_header {
            Some(at) if strcasecmp(section.as_bytes(), MAIN_SECTION.as_bytes()) == 0 => {
                let mut lines = vec![header];
                lines.extend(new);
                lines.push(eol.to_vec());
                self.lines.splice(at..at, lines);
            }
            _ => {
                if let Some(last) = self.lines.len().checked_sub(1) {
                    self.terminate(last);
                    let blank = self.lines[last].iter().all(|&c| c.is_ascii_whitespace());
                    if !blank {
                        self.lines.push(eol.to_vec());
                    }
                }
                self.lines.push(header);
                self.lines.extend(new);
            }
        }
    }

    /// The section whose line gives option `name` its value for the core
    /// and output mode of `ctx`, following Main's parse (matching sections
    /// in file order, the second pass without the refresh rate, `+name`
    /// lines); `None` when no matching section sets it (Main's default).
    /// The menus show it to explain why a value set in `[MiSTer]` is not
    /// the one in effect.
    #[cfg(test)]
    pub fn effective_section(&self, name: &str, ctx: &ParseContext) -> Option<String> {
        let mut vmode = ctx.vmode.as_deref();
        let (has_video, using_video) = self.walk(name, ctx, vmode, &mut |_, _| {});
        if has_video && !using_video {
            vmode = ctx.vmode_no_refresh.as_deref();
        }
        let mut found = None;
        self.walk(name, ctx, vmode, &mut |section, _| {
            found = Some(section.to_owned());
        });
        found
    }

    /// `ini_parse`'s section logic over the document, calling `f(section,
    /// line)` for each line setting `name` in a matching section. Returns
    /// `(has_video_sections, using_video_section)`.
    #[cfg(test)]
    fn walk(
        &self,
        name: &str,
        ctx: &ParseContext,
        vmode: Option<&str>,
        f: &mut dyn FnMut(&str, usize),
    ) -> (bool, bool) {
        let (mut has_video, mut using_video) = (false, false);
        let mut section: Option<String> = None;
        let (mut fl, mut m) = (Vec::new(), Vec::new());
        for (i, raw) in self.lines.iter().enumerate() {
            filter_line(raw, &mut fl, &mut m);
            let starts = match fl.first() {
                Some(b'[') => true,
                Some(b'+') => section.is_none(),
                _ => false,
            };
            if starts {
                let matched = match section_match(&fl[1..], ctx, vmode) {
                    SectionMatch::Yes => true,
                    SectionMatch::No => false,
                    SectionMatch::Video(m) => {
                        has_video = true;
                        using_video |= m;
                        m
                    }
                };
                section = matched.then(|| {
                    let end = fl[1..]
                        .iter()
                        .position(|&c| c == b']')
                        .map_or(fl.len(), |p| p + 1);
                    ascii(&fl[1..end])
                });
            } else if let Some(s) = &section
                && let LineKind::Assign { name_end, .. } = classify(&fl)
                && strcasecmp(&fl[..name_end], name.as_bytes()) == 0
            {
                f(s, i);
            }
        }
        (has_video, using_video)
    }
}

impl Default for IniDocument {
    fn default() -> Self {
        Self::new()
    }
}

/// A `MiSTer.ini` (or alternative INI) opened for editing: the document
/// and what the file held when it was read, to detect concurrent edits
/// and skip writes that change nothing.
#[derive(Debug, Clone)]
pub struct IniFile {
    path: PathBuf,
    /// The file's bytes when loaded (or last saved); `None` when it did
    /// not exist.
    original: Option<Vec<u8>>,
    /// The document's bytes when loaded or last saved (the example's for
    /// a missing file).
    loaded: Vec<u8>,
    /// The example a missing file started from.
    template: Option<PathBuf>,
    pub doc: IniDocument,
}

impl IniFile {
    /// Reads `path`. A missing file starts from [`EXAMPLE_INI_NAME`] in
    /// the same directory, or from an empty document: the first save
    /// creates the file from it, as the Scripts' `ini_settings.sh` does.
    /// Main itself never reads the example for a missing `MiSTer.ini`
    /// (`ini_parse` returns when `FileOpen` fails): it runs on its
    /// defaults until the file exists.
    pub fn open(path: &Path) -> Result<Self, IniError> {
        let original = read_optional(path)?;
        let mut template = None;
        let doc = match &original {
            Some(data) => IniDocument::from_bytes(data)?,
            None => {
                let example = path.with_file_name(EXAMPLE_INI_NAME);
                match read_optional(&example)? {
                    Some(data) => {
                        let doc = IniDocument::from_bytes(&data)?;
                        template = Some(example);
                        doc
                    }
                    None => IniDocument::new(),
                }
            }
        };
        Ok(Self {
            path: path.to_path_buf(),
            original,
            loaded: doc.to_bytes(),
            template,
            doc,
        })
    }

    /// Whether the file exists (it was read, or saved since).
    pub fn exists(&self) -> bool {
        self.original.is_some()
    }

    /// The example the document started from, while the file does not
    /// exist (`None` once saved, or when it started empty).
    pub fn template(&self) -> Option<&Path> {
        if self.exists() {
            None
        } else {
            self.template.as_deref()
        }
    }

    /// The INI Main reads in `root_dir` (Main's `getRootDir()`, see
    /// [`super::main_root_dir`]) for selection `alt` (0 = `MiSTer.ini`);
    /// an alternative that does not exist is refused as not found.
    #[cfg(test)]
    pub fn open_alt(root_dir: &Path, alt: u8) -> Result<Self, IniError> {
        let alts = AltInis::scan(root_dir).map_err(|e| IniError::Io {
            context: format!("read {}", root_dir.display()),
            source: e,
        })?;
        let path = alts.path(root_dir, alt).ok_or_else(|| IniError::Io {
            context: format!("alternative INI {alt}"),
            source: io::ErrorKind::NotFound.into(),
        })?;
        Self::open(&path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the document was changed since it was loaded or saved.
    pub fn is_modified(&self) -> bool {
        self.doc.to_bytes() != self.loaded
    }

    /// Writes the document if it changed: the file is read again first
    /// and must still hold what was loaded ([`IniError::Conflict`]
    /// otherwise), the previous content goes to `MiSTer.ini.bak`, then the
    /// new one replaces the file atomically. Returns whether anything was
    /// written. Two small writes per apply (about 20 KB each); nothing
    /// when unchanged.
    pub fn save(&mut self) -> Result<bool, IniError> {
        if !self.is_modified() {
            return Ok(false);
        }
        let current = read_optional(&self.path)?;
        if current != self.original {
            return Err(IniError::Conflict(self.path.clone()));
        }
        let data = self.doc.to_bytes();
        if let Some(previous) = &self.original {
            let mut backup = self.path.as_os_str().to_owned();
            backup.push(BACKUP_SUFFIX);
            super::atomic::write_atomic(Path::new(&backup), previous, None).map_err(|e| {
                IniError::Io {
                    context: format!("write {}", Path::new(&backup).display()),
                    source: e,
                }
            })?;
        }
        super::atomic::write_atomic(&self.path, &data, None).map_err(|e| IniError::Io {
            context: format!("write {}", self.path.display()),
            source: e,
        })?;
        log::info!("MiSTer.ini: saved {}", self.path.display());
        self.loaded.clone_from(&data);
        self.original = Some(data);
        Ok(true)
    }

    /// Main's view of the document for `ctx` (what the menus display).
    pub fn parsed(&self, ctx: &ParseContext) -> Parsed {
        parse(Some(&self.doc.to_bytes()), ctx)
    }
}

/// Reads a file; `None` when it does not exist.
fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, IniError> {
    match std::fs::read(path) {
        Ok(d) => Ok(Some(d)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(IniError::Io {
            context: format!("read {}", path.display()),
            source: e,
        }),
    }
}

/// The groups of options the menus show, from the study's "Options worth
/// a frontend menu" table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionGroup {
    VideoOutput,
    AnalogOutput,
    Picture,
    Audio,
    MenuOsd,
    Boot,
    Input,
    HdmiCec,
    /// Every other option, shown raw and validated.
    Expert,
}

/// One option of a menu group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuOption {
    pub group: OptionGroup,
    /// Lower-case name, as written in the file.
    pub name: &'static str,
    /// Shown but not editable (`fb_terminal`: MiSTerStation needs it).
    pub read_only: bool,
}

const fn opt(group: OptionGroup, name: &'static str) -> MenuOption {
    MenuOption {
        group,
        name,
        read_only: false,
    }
}

/// The menu-relevant options, by group, in the study's order. An option
/// may be in two groups (`hdmi_audio_96k`). Every option of [`INI_VARS`]
/// not listed in a named group is in [`OptionGroup::Expert`] (see
/// [`menu_options`]).
pub static MENU_OPTIONS: &[MenuOption] = {
    use OptionGroup::*;
    &[
        opt(VideoOutput, "video_mode"),
        opt(VideoOutput, "video_mode_ntsc"),
        opt(VideoOutput, "video_mode_pal"),
        opt(VideoOutput, "vsync_adjust"),
        opt(VideoOutput, "vscale_mode"),
        opt(VideoOutput, "vscale_border"),
        opt(VideoOutput, "vrr_mode"),
        opt(VideoOutput, "hdr"),
        opt(VideoOutput, "dvi_mode"),
        opt(VideoOutput, "hdmi_limited"),
        opt(VideoOutput, "hdmi_audio_96k"),
        opt(VideoOutput, "hdmi_game_mode"),
        opt(VideoOutput, "refresh_min"),
        opt(VideoOutput, "refresh_max"),
        opt(AnalogOutput, "vga_mode"),
        opt(AnalogOutput, "ntsc_mode"),
        opt(AnalogOutput, "composite_sync"),
        opt(AnalogOutput, "vga_scaler"),
        opt(AnalogOutput, "vga_sog"),
        opt(AnalogOutput, "forced_scandoubler"),
        opt(AnalogOutput, "direct_video"),
        opt(Picture, "video_brightness"),
        opt(Picture, "video_contrast"),
        opt(Picture, "video_saturation"),
        opt(Picture, "video_hue"),
        opt(Picture, "video_gain_offset"),
        opt(Picture, "vfilter_default"),
        opt(Picture, "vfilter_vertical_default"),
        opt(Picture, "vfilter_scanlines_default"),
        opt(Picture, "shmask_default"),
        opt(Picture, "shmask_mode_default"),
        opt(Picture, "preset_default"),
        opt(Audio, "afilter_default"),
        opt(Audio, "hdmi_audio_96k"),
        opt(MenuOsd, "osd_timeout"),
        opt(MenuOsd, "video_off"),
        opt(MenuOsd, "video_off_logo"),
        opt(MenuOsd, "osd_rotate"),
        opt(MenuOsd, "rbf_hide_datecode"),
        opt(MenuOsd, "menu_pal"),
        opt(MenuOsd, "logo"),
        opt(MenuOsd, "recents"),
        opt(MenuOsd, "browse_expand"),
        opt(MenuOsd, "lookahead"),
        opt(MenuOsd, "video_info"),
        opt(MenuOsd, "controller_info"),
        opt(MenuOsd, "osd_lock"),
        opt(MenuOsd, "osd_lock_time"),
        MenuOption {
            group: MenuOsd,
            name: "fb_terminal",
            read_only: true,
        },
        opt(Boot, "bootcore"),
        opt(Boot, "bootcore_timeout"),
        opt(Boot, "bootscreen"),
        opt(Input, "bt_auto_disconnect"),
        opt(Input, "bt_reset_before_pair"),
        opt(Input, "rumble"),
        opt(Input, "deadzone"),
        opt(Input, "dpad_threshold"),
        opt(Input, "gamepad_defaults"),
        opt(Input, "sniper_mode"),
        opt(Input, "reset_combo"),
        opt(Input, "key_menu_as_rgui"),
        opt(Input, "disable_autofire"),
        opt(Input, "autofire_rates"),
        opt(Input, "wheel_force"),
        opt(Input, "wheel_range"),
        opt(Input, "player_1_controller"),
        opt(Input, "player_2_controller"),
        opt(Input, "player_3_controller"),
        opt(Input, "player_4_controller"),
        opt(Input, "player_5_controller"),
        opt(Input, "player_6_controller"),
        opt(HdmiCec, "hdmi_cec"),
        opt(HdmiCec, "hdmi_cec_input_mode"),
        opt(HdmiCec, "hdmi_cec_power_on"),
        opt(HdmiCec, "hdmi_cec_sleep"),
        opt(HdmiCec, "hdmi_cec_wake"),
    ]
};

/// The options of `group`: [`MENU_OPTIONS`] entries, or for
/// [`OptionGroup::Expert`] every option of [`INI_VARS`] in no other
/// group, in Main's order. No allocation besides the returned list.
pub fn menu_options(group: OptionGroup) -> Vec<MenuOption> {
    if group != OptionGroup::Expert {
        return MENU_OPTIONS
            .iter()
            .filter(|o| o.group == group)
            .copied()
            .collect();
    }
    INI_VARS
        .iter()
        .filter(|v| {
            !MENU_OPTIONS
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(v.name))
        })
        .map(|v| MenuOption {
            group,
            name: lower_name(v.name),
            read_only: false,
        })
        .collect()
}

/// The lower-case spelling of an [`INI_VARS`] name, from a static table
/// (names are written lower-case in the file).
fn lower_name(upper: &'static str) -> &'static str {
    static LOWER: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let lower = LOWER.get_or_init(|| {
        INI_VARS
            .iter()
            .map(|v| v.name.to_ascii_lowercase())
            .collect()
    });
    let i = find_var(upper).expect("a table name");
    lower[i].as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> ParseContext {
        ParseContext::menu(Some((1920, 1080, 1_666_667)))
    }

    fn core(name: &str) -> ParseContext {
        ParseContext {
            core_name: name.into(),
            orig_name: name.into(),
            ..menu()
        }
    }

    fn p(text: &str) -> Parsed {
        parse(Some(text.as_bytes()), &menu())
    }

    #[test]
    fn table_matches_main() {
        assert_eq!(INI_VARS.len(), 113);
        for (i, v) in INI_VARS.iter().enumerate() {
            assert_eq!(find_var(v.name), Some(i), "{} is unique", v.name);
            assert_eq!(v.name, v.name.to_ascii_uppercase());
        }
        assert_eq!(find_var("video_mode"), Some(8));
        assert_eq!(INI_VARS[find_var("bootcore").unwrap()].max, 255);
        assert_eq!(INI_VARS[find_var("deadzone").unwrap()].min, 32);
        assert_eq!(INI_VARS[find_var("player_3_controller").unwrap()].min, 8);
        assert_eq!(INI_VARS[find_var("xbe2_shift").unwrap()].max, 0x22F);
        assert_eq!(find_var("nonsense"), None);
    }

    #[test]
    fn defaults_are_cfg_parse() {
        let c = Config::defaults();
        assert_eq!(c.uint("composite_sync"), Some(1));
        assert_eq!(c.uint("dvi_mode"), Some(2));
        assert_eq!(c.uint("controller_info"), Some(6));
        assert_eq!(c.uint("hdr_max_nits"), Some(1000));
        assert_eq!(c.str("video_gain_offset"), Some("1, 0, 1, 0, 1, 0"));
        assert_eq!(c.str("main"), Some("MiSTer"));
        assert_eq!(c.str("autofire_rates"), Some("10,15,30"));
        assert_eq!(c.uint("osd_timeout"), None);
        assert_eq!(c.int("osd_timeout"), Some(0));
        assert_eq!(c.float("refresh_min"), Some(0.0));
        assert_eq!(c.get("deadzone"), Some(&Value::StrList(vec![])));
        // a missing file gives the defaults
        assert_eq!(parse(None, &menu()).config, c);
    }

    #[test]
    fn variables_need_a_matching_section() {
        let r = p("video_info=3\n[MiSTer]\nvideo_info=4\n[SNES]\nvideo_info=5\n");
        assert_eq!(r.config.uint("video_info"), Some(4));
        assert!(r.errors.is_empty());
        let r = parse(
            Some(b"[MiSTer]\nvideo_info=4\n[snes]\nvideo_info=5\n[other]\nvideo_info=6\n"),
            &core("SNES"),
        );
        assert_eq!(r.config.uint("video_info"), Some(5));
        // the section is case-insensitive, and so are names
        let r = p("[mister]\nVIDEO_INFO 7\n");
        assert_eq!(r.config.uint("video_info"), Some(7));
    }

    #[test]
    fn line_rules() {
        // comment anywhere, leading spaces, trailing spaces, CR, quotes
        let r = p("  [MiSTer] ; main\r\n   bootcore = \"menu\"   ; x\r\nfont=a;b\n");
        assert_eq!(r.config.str("bootcore"), Some("menu"));
        assert_eq!(r.config.str("font"), Some("a"));
        assert!(r.errors.is_empty());
        // non-ASCII is dropped
        let r = p("[MiSTer]\nvga_mode=rgb\u{e9}\n");
        assert_eq!(r.config.str("vga_mode"), Some("rgb"));
        // a dropped first character stops skipping the leading spaces
        let r = p("[MiSTer]\n\"  video_info=1\n");
        assert_eq!(r.errors, [": unknown option"]);
        // a NUL byte ends the file
        let r = parse(Some(b"[MiSTer]\nvideo_info=1\0\nvideo_info=2\n"), &menu());
        assert_eq!(r.config.uint("video_info"), Some(1));
        // a line without '=' or space is ignored silently
        let r = p("[MiSTer]\nvideo_info\n");
        assert!(r.errors.is_empty());
        // no final newline
        let r = p("[MiSTer]\nvideo_info=9");
        assert_eq!(r.config.uint("video_info"), Some(9));
        // name = = value
        let r = p("[MiSTer]\nvideo_info = = 2\n");
        assert_eq!(r.config.uint("video_info"), Some(2));
    }

    #[test]
    fn long_lines_keep_1023_characters() {
        let value = "a".repeat(2000);
        let r = p(&format!("[MiSTer]\nvideo_mode={value}\n"));
        // the line keeps 1023 characters, "video_mode=" takes 11; the
        // STRING keeps sizeof - 2 = 1022
        assert_eq!(r.config.str("video_mode").unwrap().len(), 1023 - 11);
        let r = p(&format!("[MiSTer]\nbootcore={value}\n"));
        assert_eq!(r.config.str("bootcore").unwrap().len(), 254);
        let r = p("[MiSTer]\nvga_mode=0123456789abcdef\n");
        assert_eq!(r.config.str("vga_mode"), Some("0123456789abcd"));
        let r = p(&format!("[MiSTer]\nvideo_gain_offset={value}\n"));
        assert_eq!(r.config.str("video_gain_offset").unwrap().len(), 255);
    }

    #[test]
    fn wildcards_and_includes() {
        let ini =
            "[MiSTer]\nvideo_info=1\n[SNES*]\nvideo_info=2\n[shared]\nvscale_mode=3\n+shared\n";
        let r = parse(Some(ini.as_bytes()), &core("SNES_Turbo"));
        assert_eq!(r.config.uint("video_info"), Some(2));
        // "+name" does not include the [name] section: outside a matching
        // section, it starts one when "name" itself matches (MiSTer, the
        // core...), which "shared" does not
        assert_eq!(r.config.uint("vscale_mode"), Some(0));
        let ini = "[MiSTer]\n[x]\n+MiSTer\nvideo_info=4\n";
        assert_eq!(p(ini).config.uint("video_info"), Some(4));
        // inside a matching section, "+x" is a variable line without '='
        let ini = "[MiSTer]\n+other\nvideo_info=5\n";
        let r = p(ini);
        assert_eq!(r.config.uint("video_info"), Some(5));
        assert!(r.errors.is_empty());
        // the wildcard compares the characters before the last '*' only
        let r = parse(Some(b"[SN*ES]\nvideo_info=6\n"), &core("SNOOPY"));
        assert_eq!(r.config.uint("video_info"), Some(6));
        let r = parse(Some(b"[SNES*]\nvideo_info=6\n"), &core("SN"));
        assert_eq!(r.config.uint("video_info"), Some(0));
        // arcade sections
        let ctx = ParseContext {
            is_arcade: true,
            is_vertical: true,
            ..core("dkong")
        };
        let r = parse(
            Some(b"[arcade]\nvideo_info=1\n[arcade_vertical]\nosd_rotate=1\n"),
            &ctx,
        );
        assert_eq!(r.config.uint("video_info"), Some(1));
        assert_eq!(r.config.uint("osd_rotate"), Some(1));
        assert_eq!(
            p("[arcade]\nvideo_info=1\n").config.uint("video_info"),
            Some(0)
        );
    }

    #[test]
    fn video_sections_and_the_second_pass() {
        assert_eq!(
            video_mode_names(1920, 1080, 1_666_667),
            ("1920x1080@60.0".to_string(), "1920x1080".to_string())
        );
        assert_eq!(video_mode_names(640, 480, 0).0, "640x480@0.0");
        let ini = "[MiSTer]\nvideo_info=1\n[video=1920x1080@60.0]\nvideo_info=2\n";
        let r = p(ini);
        assert_eq!(r.config.uint("video_info"), Some(2));
        assert!(r.has_video_sections && r.using_video_section);
        // without the refresh rate: found by the second pass
        let ini = "[MiSTer]\nvideo_info=1\nbogus=1\n[video=1920x1080]\nvideo_info=3\n";
        let r = p(ini);
        assert_eq!(r.config.uint("video_info"), Some(3));
        // the second pass reports the errors again
        assert_eq!(r.errors, ["bogus: unknown option", "bogus: unknown option"]);
        // no match at all
        let r = p("[video=640x480]\nvideo_info=3\n");
        assert!(r.has_video_sections && !r.using_video_section);
        assert_eq!(r.config.uint("video_info"), Some(0));
        // unknown mode: no video section matches
        let r = parse(
            Some(b"[video=1920x1080]\nvideo_info=3\n"),
            &ParseContext::menu(None),
        );
        assert_eq!(r.config.uint("video_info"), Some(0));
        // only the characters before '=' are compared with "video"
        let r = p("[vid=1920x1080@60.0]\nvideo_info=4\n");
        assert_eq!(r.config.uint("video_info"), Some(4));
    }

    #[test]
    fn arrays_append_within_a_section_and_restart_with_the_next() {
        let ini = "[MiSTer]\ndeadzone=a\ndeadzone=b\ncontroller_unique_mapping=1\n\
                   controller_unique_mapping=0x10\n[SNES]\ndeadzone=c\n";
        let r = p(ini);
        assert_eq!(
            r.config.get("deadzone"),
            Some(&Value::StrList(vec!["a".into(), "b".into()]))
        );
        assert_eq!(
            r.config.get("controller_unique_mapping"),
            Some(&Value::UintList(vec![1, 16]))
        );
        let r = parse(Some(ini.as_bytes()), &core("SNES"));
        assert_eq!(
            r.config.get("deadzone"),
            Some(&Value::StrList(vec!["c".into()]))
        );
        // untouched in the second section: kept
        assert_eq!(
            r.config.get("controller_unique_mapping"),
            Some(&Value::UintList(vec![1, 16]))
        );
        // empty values do not take an item; items are capped
        let mut ini = String::from("[MiSTer]\nplayer_1_controller=\n");
        for n in 0..10 {
            ini.push_str(&format!("player_1_controller=p{n}\n"));
        }
        let r = p(&ini);
        let Some(Value::StrList(l)) = r.config.get("player_1_controller") else {
            panic!()
        };
        assert_eq!(l.len(), 8);
        assert_eq!(l[0], "p0");
        // hex arrays need 0x, and keep invalid values
        let r = p("[MiSTer]\nno_merge_vidpid=12\n");
        assert_eq!(
            r.config.get("no_merge_vidpid"),
            Some(&Value::UintList(vec![12]))
        );
        assert_eq!(r.errors, ["NO_MERGE_VIDPID: '12' invalid format"]);
    }

    #[test]
    fn numbers_as_strtoul_strtol_and_strtof() {
        assert_eq!(strtoul32(b"0x1F"), (31, 4));
        assert_eq!(strtoul32(b"010"), (8, 3));
        assert_eq!(strtoul32(b"08"), (0, 1));
        assert_eq!(strtoul32(b"0x"), (0, 1));
        assert_eq!(strtoul32(b"-1"), (u32::MAX, 2));
        assert_eq!(strtoul32(b"99999999999"), (u32::MAX, 11));
        assert_eq!(strtoul32(b"abc"), (0, 0));
        assert_eq!(strtoul32(b""), (0, 0));
        assert_eq!(strtoul32(b"+7z"), (7, 2));
        assert_eq!(strtol32(b"-10001"), (-10001, 6));
        assert_eq!(strtol32(b"-99999999999"), (i32::MIN, 12));
        assert_eq!(strtol32(b"2147483648"), (i32::MAX, 10));
        assert_eq!(strtof(b"59.94"), (59.94, 5));
        assert_eq!(strtof(b"1e2x"), (100.0, 3));
        assert_eq!(strtof(b"1e"), (1.0, 1));
        assert_eq!(strtof(b".5"), (0.5, 2));
        assert_eq!(strtof(b"-inf"), (f32::NEG_INFINITY, 4));
        assert_eq!(strtof(b"0x1p4"), (16.0, 5));
        assert_eq!(strtof(b"0x.8"), (0.5, 4));
        assert_eq!(strtof(b"x"), (0.0, 0));
        assert!(strtof(b"nan(1)").0.is_nan());
        assert_eq!(strtof(b"nan(1)").1, 6);
    }

    /// Unknown options are listed apart from the values Main cannot read,
    /// all of them, each once; Main's own error list is unchanged.
    #[test]
    fn unknown_options_are_listed_apart() {
        let r = p(
            "[MiSTer]\nvrr_min_framerate=48\nvideo_info=11\nVRR_MIN_FRAMERATE=50\n\
                   vrr_max_framerate=120\na=1\nb=1\n",
        );
        assert_eq!(
            r.errors,
            [
                "vrr_min_framerate: unknown option",
                "VIDEO_INFO: '11' out of range",
                "VRR_MIN_FRAMERATE: unknown option",
                "vrr_max_framerate: unknown option",
            ]
        );
        assert_eq!(
            r.unknown_options,
            ["vrr_min_framerate", "vrr_max_framerate", "a", "b"]
        );
        assert_eq!(r.value_errors, ["VIDEO_INFO: '11' out of range"]);
        assert_eq!(
            r.value_error_message().as_deref(),
            Some("1 INI Error\n---\nVIDEO_INFO: '11' out of range\n")
        );
        assert_eq!(
            r.error_message().unwrap().lines().next(),
            Some("4 INI Errors")
        );
        // only unknown options: no value error message
        let r = p("[MiSTer]\nvrr_min_framerate=48\n");
        assert_eq!(r.value_error_message(), None);
        assert!(r.error_message().is_some());
        // a missing file: Main's defaults, nothing to report
        let r = parse(None, &menu());
        assert!(r.errors.is_empty() && r.unknown_options.is_empty());
    }

    #[test]
    fn numeric_errors_and_clamping() {
        let r = p("[MiSTer]\nvideo_info=11\nvscale_mode=-1\nmouse_throttle=\n\
                   bootcore_timeout=1\n");
        assert_eq!(r.config.uint("video_info"), Some(10));
        assert_eq!(r.config.uint("vscale_mode"), Some(5));
        assert_eq!(r.config.uint("mouse_throttle"), Some(1));
        assert_eq!(
            r.errors,
            [
                "VIDEO_INFO: '11' out of range",
                "VSCALE_MODE: '-1' out of range",
                "MOUSE_THROTTLE: '' out of range",
                "BOOTCORE_TIMEOUT: '1' out of range",
            ]
        );
        // capped at 4
        let r = p("[MiSTer]\na=1\nb=1\nc=1\nd=1\ne=1\n");
        assert_eq!(r.errors.len(), 4);
        assert_eq!(r.errors[3], "d: unknown option");
        let r =
            p("[MiSTer]\nvideo_info=1x\nkeyrah_mode=123\njamma_vid=0x1FFFF\nhdmi_cec_clock=12.5\n");
        assert_eq!(r.config.uint("video_info"), Some(1));
        assert_eq!(r.config.uint("keyrah_mode"), Some(123));
        assert_eq!(r.config.uint("jamma_vid"), Some(0xFFFF));
        assert_eq!(r.config.float("hdmi_cec_clock"), Some(12.5));
        assert_eq!(
            r.errors,
            [
                "VIDEO_INFO: '1x' not a number",
                "KEYRAH_MODE: '123' invalid format",
                "JAMMA_VID: '0x1FFFF' out of range",
            ]
        );
        // an empty value is 0, without error when 0 is in range
        let r = p("[MiSTer]\nvideo_info=\n");
        assert!(r.errors.is_empty());
        // errors keep 127 characters
        let r = p(&format!("[MiSTer]\n{}=1\n", "x".repeat(300)));
        assert_eq!(r.errors[0].len(), 127);
        assert_eq!(
            r.error_message().unwrap(),
            format!("1 INI Error\n---\n{}\n", r.errors[0])
        );
        assert_eq!(p("[MiSTer]\n").error_message(), None);
    }

    #[test]
    fn vga_mode_sets_the_output() {
        let r = p("[MiSTer]\nypbpr=1\nvga_mode=RGB\n");
        assert_eq!(r.config.uint("ypbpr"), Some(0));
        let r = p("[MiSTer]\nvga_mode=subcarrier\ncomposite_sync=0\nforced_scandoubler=1\n");
        assert_eq!(r.config.uint("ypbpr"), Some(4));
        assert_eq!(r.config.uint("composite_sync"), Some(1));
        assert_eq!(r.config.uint("forced_scandoubler"), Some(0));
        let r = p("[MiSTer]\nypbpr=1\nvga_mode=other\n");
        assert_eq!(r.config.uint("ypbpr"), Some(1));
    }

    /// The active settings of Main_MiSTer's shipped `MiSTer.ini` (at
    /// `afb917f`), without its comment text (GPL-3.0).
    const MAIN_INI: &str = include_str!("../../../../tests/fixtures/mister-system/MiSTer.ini");

    #[test]
    fn mains_shipped_ini_parses_without_errors() {
        let r = parse(Some(MAIN_INI.as_bytes()), &menu());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let c = &r.config;
        assert_eq!(c.uint("keyrah_mode"), Some(0x18D8_0002));
        assert_eq!(c.str("vga_mode"), Some("rgb"));
        assert_eq!(c.uint("ypbpr"), Some(0));
        assert_eq!(c.int("osd_timeout"), Some(30));
        assert_eq!(c.int("bootcore_timeout"), Some(10));
        assert_eq!(c.uint("jamma_vid"), Some(0x04D8));
        assert_eq!(c.str("video_gain_offset"), Some("1,0,1,0,1,0"));
        assert_eq!(c.str("shared_folder"), Some(""));
        assert_eq!(c.uint("osd_lock_time"), Some(5));
        assert_eq!(
            c.get("controller_unique_mapping"),
            Some(&Value::UintList(vec![0]))
        );
        assert_eq!(sections(MAIN_INI.as_bytes()), ["MiSTer"]);
    }

    /// With `MISTER_MAIN_DIR` pointing at a Main_MiSTer checkout, its own
    /// `MiSTer.ini` parses without errors too.
    #[test]
    fn a_main_checkout_ini_parses_without_errors() {
        let Ok(dir) = std::env::var("MISTER_MAIN_DIR") else {
            return;
        };
        let r = parse_file(&Path::new(&dir).join("MiSTer.ini"), &menu());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
    }

    #[test]
    fn section_list() {
        let ini = b"x=1\n[MiSTer]\n[SNES]\n[snes]\n[video=640x480]\n+inc\n[ arcade ]\n";
        assert_eq!(
            sections(ini),
            ["MiSTer", "SNES", "video=640x480", " arcade "]
        );
    }

    /// Directory entries, `/` at the end of the directories' names.
    fn entries(names: &[&str]) -> Vec<AltEntry> {
        names
            .iter()
            .map(|n| {
                (
                    n.trim_end_matches('/').as_bytes().to_vec(),
                    n.ends_with('/'),
                )
            })
            .collect()
    }

    const ROOT: [&str; 7] = [
        "MiSTer.ini",
        "MiSTer_crt.ini",
        "MiSTer_dir.ini/",
        "mister_Alt_1.INI",
        "other.ini",
        "MiSTer_zzz.ini",
        "MiSTer_alt.ini",
    ];

    #[test]
    fn alternative_inis() {
        // the first three by name, then the INI folder's
        let folder = entries(&["b.ini", ".hidden.ini", "sub.ini/", "MiSTer_A.ini", "x.txt"]);
        let a = AltInis::from_entries(entries(&ROOT), folder.clone(), || false);
        let names: Vec<&str> = (0..a.count()).map(|i| a.name(i)).collect();
        assert_eq!(
            names,
            [
                "MiSTer.ini",
                "MiSTer_alt.ini",
                "mister_Alt_1.INI",
                "MiSTer_crt.ini",
                "INI/b.ini",
                "INI/MiSTer_A.ini",
            ]
        );
        assert_eq!(a.name(6), "");
        let shown: Vec<&str> = (0..a.count()).map(|i| a.display_name(i)).collect();
        assert_eq!(shown, ["Main", "alt", "Alt_1", "crt", "b", "A"]);
        assert_eq!(
            a.path(Path::new("/media/fat"), 3),
            Some(PathBuf::from("/media/fat/MiSTer_crt.ini"))
        );
        // the folder's start at 4 whatever the root holds
        let b = AltInis::from_entries(entries(&["MiSTer_x.ini"]), folder, || false);
        assert_eq!(b.name(1), "MiSTer_x.ini");
        assert_eq!(b.name(2), "");
        assert_eq!(b.path(Path::new("/media/fat"), 2), None);
        assert_eq!(b.name(4), "INI/b.ini");
    }

    #[test]
    fn alternative_inis_of_an_older_main() {
        // the first three in directory order (directories too), sorted; no
        // INI folder
        let a = AltInis::from_entries(entries(&ROOT), entries(&["b.ini"]), || true);
        let names: Vec<&str> = (0..a.count()).map(|i| a.name(i)).collect();
        assert_eq!(
            names,
            [
                "MiSTer.ini",
                "mister_Alt_1.INI",
                "MiSTer_crt.ini",
                "MiSTer_dir.ini"
            ]
        );
        // Main's version is not looked up when the rules agree
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("MiSTer_x.ini"), "").unwrap();
        let b = AltInis::scan_for(t.path(), || panic!("not needed")).unwrap();
        assert_eq!(b.name(1), "MiSTer_x.ini");
    }

    #[test]
    fn altcfg_from_reserved_memory() {
        let t = tempfile::tempdir().unwrap();
        let mem = t.path().join("mem");
        let f = std::fs::File::create_new(&mem).unwrap();
        // sparse: only the last page is written
        f.set_len(0x2000_0000).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 0);
        use std::os::unix::fs::FileExt;
        f.write_all_at(&[0x34, 0x99, 0xBA, 2], 0x1FFF_FF04).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 2);
        f.write_all_at(&[0x35], 0x1FFF_FF04).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 0);
        // written as Main's OSD does, nothing else touched
        write_altcfg(&mem, 3).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 3);
        let mut page = [0; 0x1000];
        f.read_exact_at(&mut page, 0x1FFF_F000).unwrap();
        assert_eq!(page[0xF04..0xF08], [0x34, 0x99, 0xBA, 3]);
        assert_eq!(page.iter().filter(|b| **b != 0).count(), 4);
        assert!(read_altcfg(&t.path().join("missing")).is_err());
        assert!(write_altcfg(&t.path().join("missing"), 1).is_err());
    }
}

#[cfg(test)]
mod editor_tests {
    use super::*;

    fn doc(text: &str) -> IniDocument {
        IniDocument::from_bytes(text.as_bytes()).unwrap()
    }

    fn text(d: &IniDocument) -> String {
        String::from_utf8(d.to_bytes()).unwrap()
    }

    fn menu() -> ParseContext {
        ParseContext::menu(Some((1920, 1080, 1_666_667)))
    }

    /// The shipped `MiSTer.ini` fixture with its comments and alignment.
    const COMMENTED: &str =
        include_str!("../../../../tests/fixtures/mister-system/MiSTer_commented.ini");

    #[test]
    fn a_per_core_main_is_added_then_removed_as_update_all_does() {
        let original = "[MiSTer]\nvideo_mode=8\n";
        let mut d = doc(original);
        assert!(d.set("RA_*", "main", "MiSTer_RA").unwrap());
        assert_eq!(
            text(&d),
            "[MiSTer]\nvideo_mode=8\n\n[RA_*]\nmain=MiSTer_RA\n"
        );
        assert!(!d.set("RA_*", "main", "MiSTer_RA").unwrap());
        // another value is left alone
        assert!(!d.remove_value("RA_*", "main", "MiSTer_X").unwrap());
        assert!(d.remove_value("RA_*", "main", "mister_ra").unwrap());
        assert_eq!(text(&d), original);
        // a section keeping other lines stays, with them
        let mut d = doc("[MiSTer]\n\n[RA_*]\n; mine\nmain=MiSTer_RA\nvga_scaler=1\n");
        assert!(d.remove_value("RA_*", "main", "MiSTer_RA").unwrap());
        assert_eq!(text(&d), "[MiSTer]\n\n[RA_*]\n; mine\nvga_scaler=1\n");
        assert!(d.remove_value("RA_*", "nonsense", "x").is_err());
    }

    #[test]
    fn validation_follows_mains_parser() {
        assert_eq!(
            validate("video_info", "3").unwrap(),
            find_var("VIDEO_INFO").unwrap()
        );
        assert!(validate("VIDEO_INFO", "10").is_ok());
        let err = |n: &str, v: &str| validate(n, v).unwrap_err().to_string();
        assert_eq!(err("video_info", "11"), "VIDEO_INFO: '11' out of range");
        assert_eq!(err("video_info", "1x"), "VIDEO_INFO: '1x' not a number");
        assert_eq!(err("video_info", "08"), "VIDEO_INFO: '08' not a number");
        assert_eq!(
            err("keyrah_mode", "123"),
            "KEYRAH_MODE: '123' invalid format"
        );
        assert!(validate("keyrah_mode", "0x18D80002").is_ok());
        assert_eq!(err("nonsense", "1"), "nonsense: unknown option");
        assert_eq!(err("video_info", ""), "VIDEO_INFO: '' is empty");
        assert!(validate("bootcore_timeout", "2").is_ok());
        assert!(validate("bootcore_timeout", "1").is_err());
        assert!(validate("spinner_throttle", "-10000").is_ok());
        assert!(validate("refresh_min", "49.5").is_ok());
        assert!(validate("refresh_min", "151").is_err());
        assert!(validate("hdmi_cec_clock", "nan").is_err());
        // characters Main drops, separators, comments
        assert!(err("bootcore", "\"menu\"").contains("which Main drops"));
        assert!(err("bootcore", "caf\u{e9}").contains("which Main drops"));
        assert!(err("bootcore", "a;b").contains("which Main drops"));
        assert!(err("bootcore", "a\nb").contains("which Main drops"));
        assert!(err("bootcore", " a").contains("separator"));
        assert!(err("bootcore", "=a").contains("separator"));
        assert!(err("bootcore", "a ").contains("ends with a space"));
        // strings: the length Main keeps
        assert!(validate("vga_mode", "subcarrier").is_ok());
        assert!(validate("vga_mode", &"a".repeat(14)).is_ok());
        assert!(validate("vga_mode", &"a".repeat(15)).is_err());
        assert!(validate("bootcore", &"a".repeat(254)).is_ok());
        assert!(validate("bootcore", &"a".repeat(255)).is_err());
        // and the 1023-character line (Main reads 32 tokens of it)
        let long = |n: usize| "1,".repeat(n / 2) + &"1".repeat(n % 2);
        assert!(validate("video_mode", &long(1023 - 11)).is_ok());
        assert!(
            err("video_mode", &long(1023 - 10)).contains("too long"),
            "{}",
            err("video_mode", &long(1023 - 10))
        );
        // lists: one item each
        assert!(validate("deadzone", "0x046d:0xc21d,4").is_ok());
        // video modes as parse_custom_video_mode classifies them
        for ok in [
            "8",
            "0",
            "14,pr",
            "0x8",
            "1920,1080,60",
            "1920,1080,59.94,cvt,+HSYNC",
            "1280,1024,60,cvtrb",
            "640,16,96,48,480,10,2,33,25175",
            "640,16,96,48,480,10,2,33,25175,0,1",
            &"1,".repeat(21),
            &"1,".repeat(40),
            ",,8,,",
        ] {
            assert!(validate("video_mode", ok).is_ok(), "{ok}");
            assert!(validate("video_mode_pal", ok).is_ok(), "{ok}");
        }
        assert!(err("video_mode", "15").contains("presets 0 to 14"));
        assert!(err("video_mode_ntsc", "8,+wide").contains("unknown flag '+wide'"));
        assert!(err("video_mode", "1920,1080").contains("has 2 numbers"));
        assert!(err("video_mode", "1,2,3,4,5,6,7,8,9,10").contains("has 10 numbers"));
        assert!(err("video_mode", "1920x1080").contains("unknown flag"));
        assert!(err("video_mode", "0,1080,60").contains("zero width"));
        assert!(err("video_mode", "1920,1080,0").contains("refresh"));
        assert!(err("video_mode", "1920,1080,inf").contains("refresh"));
        // the other string options are not modes
        assert!(validate("bootcore", "15").is_ok());
        assert!(validate("deadzone", "").is_err());
        assert!(validate("no_merge_vidpid", "0x12345678").is_ok());
        assert!(validate("no_merge_vidpid", "12").is_err());
        // fb_terminal stays on
        assert!(matches!(
            validate("fb_terminal", "0"),
            Err(IniError::Protected { .. })
        ));
        assert!(validate("fb_terminal", "2").is_ok());
        // sections
        assert!(validate_section("SNES").is_ok());
        assert!(validate_section("video=1920x1080@60.0").is_ok());
        assert!(validate_section("SNES*").is_ok());
        assert!(validate_section("").is_err());
        assert!(validate_section("a]b").is_err());
        assert!(validate_section(" x").is_err());
        assert!(validate_section("x;y").is_err());
    }

    #[test]
    fn round_trip_is_byte_exact() {
        for t in [
            "",
            "[MiSTer]\nvideo_info=1",
            "[MiSTer]\r\nvideo_info=1\r\n",
            COMMENTED,
        ] {
            assert_eq!(text(&doc(t)), t);
        }
        assert!(matches!(
            IniDocument::from_bytes(b"[MiSTer]\0\n"),
            Err(IniError::NulByte)
        ));
    }

    #[test]
    fn set_replaces_the_value_and_keeps_the_rest_of_the_line() {
        let mut d = doc("; head\n[MiSTer]\n  VIDEO_INFO = 3   ; seconds\nlogo=1\n");
        assert!(d.set("MiSTer", "video_info", "10").unwrap());
        assert_eq!(
            text(&d),
            "; head\n[MiSTer]\n  VIDEO_INFO = 10  ; seconds\nlogo=1\n"
        );
        // same value: unchanged
        assert!(!d.set("mister", "video_info", "10").unwrap());
        // the comment column is kept, with at least one space
        let mut d = doc("[MiSTer]\nvga_mode=rgb           ; supported modes\n");
        d.set("MiSTer", "vga_mode", "subcarrier").unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\nvga_mode=subcarrier    ; supported modes\n"
        );
        d.set("MiSTer", "vga_mode", "subcarrier").unwrap();
        let mut d = doc("[MiSTer]\nbootcore=x ; c\n");
        d.set("MiSTer", "bootcore", "lastcore").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nbootcore=lastcore ; c\n");
        // tabs before the comment are kept as they are
        let mut d = doc("[MiSTer]\nlogo=1\t; c\n");
        d.set("MiSTer", "logo", "0").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nlogo=0\t; c\n");
        // dropped characters around the value go with it
        let mut d = doc("[MiSTer]\nbootcore = \"menu\"\r\n");
        d.set("MiSTer", "bootcore", "lastcore").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nbootcore = lastcore\r\n");
        // an empty value, a "name value" line, no final newline
        let mut d = doc("[MiSTer]\nvideo_mode=\nvideo_info 3");
        d.set("MiSTer", "video_mode", "8").unwrap();
        d.set("MiSTer", "video_info", "4").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nvideo_mode=8\nvideo_info 4");
        // the last line of the section is the one Main keeps
        let mut d = doc("[MiSTer]\nlogo=1\nlogo=1\n[SNES]\nlogo=1\n");
        d.set("MiSTer", "logo", "0").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nlogo=1\nlogo=0\n[SNES]\nlogo=1\n");
        // also across two blocks of the same section
        let mut d = doc("[MiSTer]\nlogo=1\n[SNES]\n[MiSTer]\nrumble=1\n");
        d.set("MiSTer", "logo", "0").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nlogo=0\n[SNES]\n[MiSTer]\nrumble=1\n");
        d.set("MiSTer", "recents", "1").unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\nlogo=0\n[SNES]\n[MiSTer]\nrumble=1\nrecents=1\n"
        );
        // invalid values change nothing
        let before = d.clone();
        assert!(d.set("MiSTer", "logo", "2").is_err());
        assert!(d.set("MiSTer", "deadzone", "x").is_err());
        assert_eq!(d, before);
    }

    #[test]
    fn set_uncomments_placeholders_or_adds_a_line() {
        let mut d =
            doc("[MiSTer]\n;dvi_mode=0\n; video_gain_offset= -1, 1\nlogo=1\n\n; next\n[SNES]\n");
        d.set("MiSTer", "dvi_mode", "1").unwrap();
        // "; text" comments are not placeholders
        d.set("MiSTer", "video_gain_offset", "1,0,1,0,1,0").unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\ndvi_mode=1\n; video_gain_offset= -1, 1\nlogo=1\n\
             video_gain_offset=1,0,1,0,1,0\n\n; next\n[SNES]\n"
        );
        // a placeholder with its own comment
        let mut d = doc("[MiSTer]\n;;bootscreen=0          ; uncomment to disable\n");
        d.set("MiSTer", "bootscreen", "1").unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\nbootscreen=1            ; uncomment to disable\n"
        );
        // an empty section: right after the header
        let mut d = doc("[MiSTer]\n\n[SNES]\nlogo=0\n");
        d.set("SNES", "video_info", "2").unwrap();
        d.set("MiSTer", "video_info", "1").unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\nvideo_info=1\n\n[SNES]\nlogo=0\nvideo_info=2\n"
        );
        // CRLF files get CRLF lines; a missing final newline is added
        let mut d = doc("[MiSTer]\r\nlogo=1");
        d.set("MiSTer", "rumble", "0").unwrap();
        assert_eq!(text(&d), "[MiSTer]\r\nlogo=1\r\nrumble=0\r\n");
    }

    #[test]
    fn missing_sections_are_created() {
        // a core section goes to the end, after a blank line
        let mut d = doc("[MiSTer]\nlogo=1");
        d.set("SNES", "vscale_mode", "1").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nlogo=1\n\n[SNES]\nvscale_mode=1\n");
        // [MiSTer] before the first section, so the others still override it
        let mut d = doc("; my settings\n[video=640x480]\nvideo_info=1\n");
        d.set("MiSTer", "video_info", "2").unwrap();
        assert_eq!(
            text(&d),
            "; my settings\n[MiSTer]\nvideo_info=2\n\n[video=640x480]\nvideo_info=1\n"
        );
        // an empty file
        let mut d = IniDocument::new();
        d.set("MiSTer", "logo", "0").unwrap();
        assert_eq!(text(&d), "[MiSTer]\nlogo=0\n");
        assert!(d.has_section("mister"));
        assert_eq!(d.sections(), ["MiSTer"]);
        // the written value is what Main reads
        let r = parse(Some(&d.to_bytes()), &menu());
        assert_eq!(r.config.uint("logo"), Some(0));
        assert!(r.errors.is_empty());
    }

    #[test]
    fn get_and_unset() {
        let mut d = doc("logo=0\n[MiSTer]\nlogo = \"1\" ; x\n[SNES]\nlogo=0\n");
        assert_eq!(d.get("MiSTer", "LOGO").as_deref(), Some("1"));
        assert_eq!(d.get("snes", "logo").as_deref(), Some("0"));
        assert_eq!(d.get("MiSTer", "rumble"), None);
        assert_eq!(d.get("Other", "logo"), None);
        assert_eq!(d.unset("SNES", "logo").unwrap(), 1);
        assert_eq!(
            text(&d),
            "logo=0\n[MiSTer]\nlogo = \"1\" ; x\n[SNES]\n;logo=0\n"
        );
        assert_eq!(d.get("SNES", "logo"), None);
        // a later set uncomments it
        d.set("SNES", "logo", "1").unwrap();
        assert_eq!(
            text(&d),
            "logo=0\n[MiSTer]\nlogo = \"1\" ; x\n[SNES]\nlogo=1\n"
        );
        assert_eq!(d.unset("Other", "logo").unwrap(), 0);
        assert!(d.unset("MiSTer", "nonsense").is_err());
        // dvi_mode back to "auto" (2), which cannot be written
        let mut d = doc("[MiSTer]\n  dvi_mode=1\n");
        d.unset("MiSTer", "dvi_mode").unwrap();
        assert_eq!(text(&d), "[MiSTer]\n  ;dvi_mode=1\n");
        let r = parse(Some(&d.to_bytes()), &menu());
        assert_eq!(r.config.uint("dvi_mode"), Some(2));
    }

    #[test]
    fn lists() {
        let mut d = doc(
            "[MiSTer]\ndeadzone=a\nlogo=1\ndeadzone=b\n[SNES]\n[MiSTer]\ndeadzone=c\ndeadzone=d\n",
        );
        assert_eq!(d.get_list("MiSTer", "deadzone"), ["c", "d"]);
        assert!(matches!(
            d.set("MiSTer", "deadzone", "x"),
            Err(IniError::WrongKind { list: true, .. })
        ));
        assert!(matches!(
            d.set_list("MiSTer", "logo", &["1"]),
            Err(IniError::WrongKind { list: false, .. })
        ));
        // fewer items: extra lines removed, in the last block only
        d.set_list("MiSTer", "deadzone", &["e"]).unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\ndeadzone=a\nlogo=1\ndeadzone=b\n[SNES]\n[MiSTer]\ndeadzone=e\n"
        );
        // more items: added after the last one
        d.set_list("MiSTer", "deadzone", &["e", "f", "g"]).unwrap();
        assert_eq!(
            text(&d),
            "[MiSTer]\ndeadzone=a\nlogo=1\ndeadzone=b\n[SNES]\n[MiSTer]\ndeadzone=e\n\
             deadzone=f\ndeadzone=g\n"
        );
        let r = parse(Some(&d.to_bytes()), &menu());
        assert_eq!(
            r.config.get("deadzone"),
            Some(&Value::StrList(vec!["e".into(), "f".into(), "g".into()]))
        );
        // an empty list comments out every line of the section
        d.set_list("MiSTer", "deadzone", &[]).unwrap();
        assert!(d.get_list("MiSTer", "deadzone").is_empty());
        let r = parse(Some(&d.to_bytes()), &menu());
        assert_eq!(r.config.get("deadzone"), Some(&Value::StrList(vec![])));
        // new list in a new section
        d.set_list("N64", "controller_unique_mapping", &["0x1", "2"])
            .unwrap();
        assert!(
            text(&d)
                .ends_with("[N64]\ncontroller_unique_mapping=0x1\ncontroller_unique_mapping=2\n")
        );
        // capacity and item validation
        let nine = ["p"; 9];
        assert!(d.set_list("MiSTer", "player_1_controller", &nine).is_err());
        assert!(
            d.set_list("MiSTer", "player_1_controller", &nine[..8])
                .is_ok()
        );
        assert!(d.set_list("MiSTer", "no_merge_vidpid", &["1"]).is_err());
    }

    #[test]
    fn effective_section_follows_mains_parse() {
        let d = doc(
            "[MiSTer]\nvideo_info=1\n[SNES]\nvideo_info=2\n[video=1920x1080]\nvscale_mode=1\n\
             [MiSTer]\nvscale_mode=2\n",
        );
        assert_eq!(
            d.effective_section("video_info", &menu()).as_deref(),
            Some("MiSTer")
        );
        let snes = ParseContext {
            core_name: "SNES".into(),
            orig_name: "SNES".into(),
            ..menu()
        };
        assert_eq!(
            d.effective_section("video_info", &snes).as_deref(),
            Some("SNES")
        );
        // the later [MiSTer] block wins over the video section
        assert_eq!(
            d.effective_section("vscale_mode", &menu()).as_deref(),
            Some("MiSTer")
        );
        // found by the second pass, without the refresh rate
        let d = doc("[MiSTer]\nvscale_mode=2\n[video=1920x1080]\nvscale_mode=1\n");
        assert_eq!(
            d.effective_section("vscale_mode", &menu()).as_deref(),
            Some("video=1920x1080")
        );
        assert_eq!(d.effective_section("logo", &menu()), None);
        // "+name" lines start a section outside a matching one
        let d = doc("[other]\n+MiSTer\nlogo=0\n");
        assert_eq!(
            d.effective_section("logo", &menu()).as_deref(),
            Some("MiSTer")
        );
    }

    #[test]
    fn the_shipped_ini_is_edited_in_place() {
        let mut d = doc(COMMENTED);
        d.set("MiSTer", "vscale_mode", "4").unwrap();
        d.set("MiSTer", "video_mode", "8").unwrap();
        d.set("MiSTer", "dvi_mode", "0").unwrap();
        let after = text(&d);
        let changed: Vec<(&str, &str)> = COMMENTED
            .lines()
            .zip(after.lines())
            .filter(|(a, b)| a != b)
            .collect();
        assert_eq!(after.lines().count(), COMMENTED.lines().count());
        assert_eq!(changed.len(), 3, "{changed:?}");
        let r = parse(Some(&d.to_bytes()), &menu());
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.config.uint("vscale_mode"), Some(4));
        assert_eq!(r.config.str("video_mode"), Some("8"));
        assert_eq!(r.config.uint("dvi_mode"), Some(0));
    }

    #[test]
    fn files_are_saved_atomically_with_one_backup() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join(INI_NAME);
        // missing file: starts from the example, no backup
        std::fs::write(t.path().join(EXAMPLE_INI_NAME), "[MiSTer]\n;logo=1\n").unwrap();
        let mut f = IniFile::open(&path).unwrap();
        assert!(!f.exists());
        assert_eq!(
            f.template(),
            Some(t.path().join(EXAMPLE_INI_NAME).as_path())
        );
        assert!(!f.is_modified());
        assert!(!f.save().unwrap());
        assert!(!path.exists());
        f.doc.set("MiSTer", "logo", "0").unwrap();
        assert!(f.is_modified());
        assert!(f.save().unwrap());
        assert!(f.exists());
        assert_eq!(f.template(), None);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[MiSTer]\nlogo=0\n"
        );
        assert!(!t.path().join("MiSTer.ini.bak").exists());
        // second change: the previous content is the backup
        f.doc.set("MiSTer", "logo", "1").unwrap();
        assert!(f.save().unwrap());
        assert_eq!(
            std::fs::read_to_string(t.path().join("MiSTer.ini.bak")).unwrap(),
            "[MiSTer]\nlogo=0\n"
        );
        assert!(!f.save().unwrap());
        // a concurrent edit is detected, nothing is written
        std::fs::write(&path, "[MiSTer]\nlogo=1\nrumble=0\n").unwrap();
        f.doc.set("MiSTer", "logo", "0").unwrap();
        assert!(matches!(f.save(), Err(IniError::Conflict(_))));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[MiSTer]\nlogo=1\nrumble=0\n"
        );
        let f = IniFile::open(&path).unwrap();
        assert_eq!(f.parsed(&menu()).config.uint("rumble"), Some(0));
        // no example either: an empty document
        let other = t.path().join("sub");
        std::fs::create_dir(&other).unwrap();
        let f = IniFile::open(&other.join(INI_NAME)).unwrap();
        assert_eq!(f.doc, IniDocument::new());
        assert!(!f.exists() && f.template().is_none());
        // alternative INIs (Main lists MiSTer_example.ini as one too)
        std::fs::write(t.path().join("MiSTer_crt.ini"), "[MiSTer]\n").unwrap();
        let f = IniFile::open_alt(t.path(), 1).unwrap();
        assert_eq!(f.path(), t.path().join("MiSTer_crt.ini"));
        let f = IniFile::open_alt(t.path(), 2).unwrap();
        assert_eq!(f.path(), t.path().join(EXAMPLE_INI_NAME));
        assert!(IniFile::open_alt(t.path(), 3).is_err());
        assert_eq!(IniFile::open_alt(t.path(), 0).unwrap().path(), path);
    }

    #[test]
    fn menu_groups_cover_every_option() {
        for o in MENU_OPTIONS {
            assert!(find_var(o.name).is_some(), "{}", o.name);
            assert_eq!(o.name, o.name.to_ascii_lowercase());
        }
        let expert = menu_options(OptionGroup::Expert);
        for v in &INI_VARS {
            let listed = MENU_OPTIONS
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(v.name))
                || expert.iter().any(|o| o.name.eq_ignore_ascii_case(v.name));
            assert!(listed, "{}", v.name);
        }
        assert!(expert.iter().any(|o| o.name == "keyrah_mode"));
        assert!(expert.iter().all(|o| o.name != "video_mode"));
        let video = menu_options(OptionGroup::VideoOutput);
        assert_eq!(video[0].name, "video_mode");
        assert!(
            menu_options(OptionGroup::Audio)
                .iter()
                .any(|o| o.name == "hdmi_audio_96k")
        );
        let osd = menu_options(OptionGroup::MenuOsd);
        assert!(osd.iter().any(|o| o.name == "fb_terminal" && o.read_only));
        assert_eq!(menu_options(OptionGroup::Input).len(), 19);
    }
}
