//! `MiSTer.ini` as Main_MiSTer reads it (`cfg.cpp` at `afb917f`): the
//! option table (`ini_vars`), the defaults (`cfg_parse`), the line,
//! section and value rules, the error list, and the alternative INI files
//! (`cfg_get_name`, `cfg_get_label`, `altcfg`). Read-only: Main never
//! writes the INI and neither does this module yet (the format-preserving
//! editor comes with wave 2).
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
//! open.

use std::io;
use std::path::{Path, PathBuf};

/// `ini_vartypes_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarType {
    Uint8,
    Int8,
    Uint16,
    Int16,
    Uint32,
    Int32,
    Hex8,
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
        matches!(
            self,
            VarType::Hex8 | VarType::Hex16 | VarType::Hex32 | VarType::Hex32Arr
        )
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
                VarType::Int8 | VarType::Int16 | VarType::Int32 => Value::Int(0),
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
    pub fn int(&self, name: &str) -> Option<i32> {
        match self.get(name)? {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// A float option.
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
}

impl Parsed {
    /// `cfg_check_errors`: the message Main shows on the OSD when
    /// `sanity_check=1`, `None` without errors.
    pub fn error_message(&self) -> Option<String> {
        if self.errors.is_empty() {
            return None;
        }
        let mut msg = format!(
            "{} INI Error{}\n---",
            self.errors.len(),
            if self.errors.len() > 1 { "s" } else { "" }
        );
        for e in &self.errors {
            msg.push('\n');
            msg.push_str(e);
            msg.push('\n');
        }
        Some(msg)
    }
}

/// `cfg_parse` on the content of an INI file; `None` when the file does
/// not exist (`FileOpen` failed): the defaults.
pub fn parse(data: Option<&[u8]>, ctx: &ParseContext) -> Parsed {
    let mut p = Parser {
        ctx,
        config: Config::defaults(),
        append: [false; INI_VARS.len()],
        errors: Vec::new(),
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
    }
}

/// [`parse`] on a file.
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
    has_video_sections: bool,
    using_video_section: bool,
    line: Vec<u8>,
}

impl Parser<'_> {
    /// `cfg_error`.
    fn error(&mut self, mut msg: String) {
        if self.errors.len() >= ERRORS_MAX {
            return;
        }
        msg.truncate(ERRORS_STRLEN - 1);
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
        // get section start marker (`[` or the include marker `+`)
        let buf = &line[1..];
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
        let ctx = self.ctx;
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
            return true;
        } else if let Some(eq) = eq_pos
            && strncasecmp(name, b"video", eq) == 0
        {
            self.has_video_sections = true;
            if vmode.is_some_and(|v| strcasecmp(&name[eq + 1..], v.as_bytes()) == 0) {
                self.using_video_section = true;
                return true;
            }
            return false;
        }
        false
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
            self.error(format!("{}: unknown option", ascii(name)));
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
        let mut out_of_range = true;
        let invalid_format = var.ty.is_hex() && strncasecmp(text, b"0x", 2) != 0;
        let (num, used) = match var.ty {
            VarType::Int8 | VarType::Int16 | VarType::Int32 => {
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

        let shown = ascii(text);
        if used < text.len() {
            self.error(format!("{}: '{shown}' not a number", var.name));
        } else if out_of_range {
            self.error(format!("{}: '{shown}' out of range", var.name));
        } else if invalid_format {
            self.error(format!("{}: '{shown}' invalid format", var.name));
        }
        num
    }
}

/// The alternative INI files of a root directory, as `cfg_get_name`
/// finds them: the first three `MiSTer_*.ini` names in directory order,
/// then sorted case-insensitively.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AltInis {
    names: [String; 3],
}

impl AltInis {
    /// Reads `dir` (Main's `getRootDir()`).
    pub fn scan(dir: &Path) -> io::Result<Self> {
        let entries = std::fs::read_dir(dir)?;
        Ok(Self::from_names(entries.filter_map(|e| {
            use std::os::unix::ffi::OsStrExt;
            e.ok().map(|e| e.file_name().as_bytes().to_vec())
        })))
    }

    /// From directory entry names, in `readdir` order (directories
    /// included, as Main does not check the type).
    pub fn from_names<I: IntoIterator<Item = Vec<u8>>>(names: I) -> Self {
        let mut found: [Vec<u8>; 3] = Default::default();
        let mut i = 0;
        for name in names {
            if i >= 3 {
                break;
            }
            if strncasecmp(&name, b"MiSTer_", 7) == 0
                && name.len() >= 4
                && strcasecmp(&name[name.len() - 4..], b".ini") == 0
            {
                // snprintf(names[i], 64, ...)
                found[i] = name[..name.len().min(63)].to_vec();
                i += 1;
            }
        }
        for _ in 1..3 {
            for j in 1..3 {
                let (a, b) = (&found[j - 1], &found[j]);
                if (a.is_empty() && !b.is_empty())
                    || (!a.is_empty() && !b.is_empty() && strcasecmp(a, b) > 0)
                {
                    found.swap(j - 1, j);
                }
            }
        }
        Self {
            names: found.map(|n| String::from_utf8_lossy(&n).into_owned()),
        }
    }

    /// `cfg_get_name(alt)`: `MiSTer.ini` for 0 (and 4 and more), else the
    /// alternative file (empty when there is none).
    pub fn name(&self, alt: u8) -> &str {
        if alt != 0 && alt < 4 {
            &self.names[usize::from(alt) - 1]
        } else {
            "MiSTer.ini"
        }
    }

    /// The INI file Main reads for `alt` in `root_dir`; `None` when that
    /// alternative does not exist.
    pub fn path(&self, root_dir: &Path, alt: u8) -> Option<PathBuf> {
        let name = self.name(alt);
        (!name.is_empty()).then(|| root_dir.join(name))
    }

    /// `cfg_get_label(alt)`: `Main`, `Alt1`..`Alt3`, ` -- `, or the first
    /// four characters after `MiSTer_` padded with spaces.
    pub fn label(&self, alt: u8) -> String {
        if alt == 0 {
            return "Main".into();
        }
        let name = self.name(alt).as_bytes();
        if name.is_empty() {
            return " -- ".into();
        }
        // snprintf(label, 6, "%s", name + 7)
        let after = name.get(7..).unwrap_or(&[]);
        let mut label: Vec<u8> = after[..after.len().min(5)].to_vec();
        if let Some(p) = label.iter().rposition(|&c| c == b'.') {
            label.truncate(p);
        }
        for (alias, shown) in [
            (&b"alt"[..], "Alt1"),
            (b"alt_1", "Alt1"),
            (b"alt_2", "Alt2"),
            (b"alt_3", "Alt3"),
        ] {
            if strcasecmp(&label, alias) == 0 {
                return shown.into();
            }
        }
        label.resize(label.len().max(4), b' ');
        label.truncate(4);
        String::from_utf8_lossy(&label).into_owned()
    }
}

/// Physical address of the page holding Main's INI selection.
const ALTCFG_PAGE: libc::off_t = 0x1FFF_F000;
/// Offset of the selection in that page (`0x1FFFFF04`).
const ALTCFG_OFFSET: usize = 0xF04;

/// `altcfg()` (`user_io.cpp`): the INI the user selected in the menu
/// core's OSD (0 = `MiSTer.ini`), kept in reserved memory at `0x1FFFFF04`
/// as `34 99 BA <alt>`; 0 when the magic is missing. `dev_mem` is
/// `/dev/mem` (any file in tests). Mapped read-only, like Main's
/// `shmem_map` but without write access.
pub fn read_altcfg(dev_mem: &Path) -> io::Result<u8> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_SYNC | libc::O_CLOEXEC)
        .open(dev_mem)?;
    const SIZE: usize = 0x1000;
    // SAFETY: maps one page of an open file read-only; the mapping is only
    // read through `ptr` below and unmapped before returning.
    unsafe {
        let ptr = libc::mmap(
            std::ptr::null_mut(),
            SIZE,
            libc::PROT_READ,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            ALTCFG_PAGE,
        );
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let par = ptr.cast::<u8>().add(ALTCFG_OFFSET);
        let bytes = [
            par.read_volatile(),
            par.add(1).read_volatile(),
            par.add(2).read_volatile(),
            par.add(3).read_volatile(),
        ];
        libc::munmap(ptr, SIZE);
        Ok(if bytes[..3] == [0x34, 0x99, 0xBA] {
            bytes[3]
        } else {
            0
        })
    }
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

    #[test]
    fn alternative_inis() {
        let names = |v: &[&str]| v.iter().map(|s| s.as_bytes().to_vec()).collect::<Vec<_>>();
        let a = AltInis::from_names(names(&[
            "MiSTer.ini",
            "MiSTer_crt.ini",
            "mister_Alt_1.INI",
            "other.ini",
            "MiSTer_alt.ini",
            "MiSTer_zzz.ini",
        ]));
        // the first three in directory order, sorted
        assert_eq!(a.name(0), "MiSTer.ini");
        assert_eq!(a.name(1), "MiSTer_alt.ini");
        assert_eq!(a.name(2), "mister_Alt_1.INI");
        assert_eq!(a.name(3), "MiSTer_crt.ini");
        assert_eq!(a.name(4), "MiSTer.ini");
        assert_eq!(a.label(0), "Main");
        assert_eq!(a.label(1), "Alt1");
        assert_eq!(a.label(2), "Alt1");
        assert_eq!(a.label(3), "crt ");
        assert_eq!(
            a.path(Path::new("/media/fat"), 3),
            Some(PathBuf::from("/media/fat/MiSTer_crt.ini"))
        );
        let b = AltInis::from_names(names(&["MiSTer_abcdefgh.ini"]));
        assert_eq!(b.label(1), "abcd");
        assert_eq!(b.label(2), " -- ");
        assert_eq!(b.name(2), "");
        assert_eq!(b.path(Path::new("/media/fat"), 2), None);
        let c = AltInis::from_names(names(&["MiSTer_alt_3.ini", "MiSTer_alt_2.ini"]));
        assert_eq!(c.label(1), "Alt2");
        assert_eq!(c.label(2), "Alt3");

        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("MiSTer_x.ini"), "").unwrap();
        assert_eq!(AltInis::scan(t.path()).unwrap().name(1), "MiSTer_x.ini");
    }

    #[test]
    fn altcfg_from_reserved_memory() {
        let t = tempfile::tempdir().unwrap();
        let mem = t.path().join("mem");
        let f = std::fs::File::create(&mem).unwrap();
        // sparse: only the last page is written
        f.set_len(0x2000_0000).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 0);
        use std::os::unix::fs::FileExt;
        f.write_all_at(&[0x34, 0x99, 0xBA, 2], 0x1FFF_FF04).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 2);
        f.write_all_at(&[0x35], 0x1FFF_FF04).unwrap();
        assert_eq!(read_altcfg(&mem).unwrap(), 0);
        assert!(read_altcfg(&t.path().join("missing")).is_err());
    }
}
