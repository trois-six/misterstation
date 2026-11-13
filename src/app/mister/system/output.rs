//! MiSTer's audio and video output settings, which live in `MiSTer.ini`,
//! as typed values: what the "Video output", "Analog output", "Picture"
//! and "Audio" menus read and write.
//!
//! Each setting is a type implementing [`Setting`]: [`get`] reads the
//! value Main uses from a parsed INI ([`super::ini::parse`]), [`set`]
//! writes it into a section of an [`IniDocument`] (validated like every
//! INI write), [`reset`] removes it from that section so the enclosing
//! sections (or Main's default) apply again. Values follow Main_MiSTer
//! (`cfg.cpp`, `video.cpp`, `audio.cpp` at `afb917f`):
//!
//! * `video_mode`, `video_mode_ntsc`, `video_mode_pal`: [`VideoMode`],
//!   classified as `parse_custom_video_mode` does (preset number,
//!   calculated `w,h,refresh`, custom modeline, raw PLL values, flags).
//! * `dvi_mode`: "auto" is Main's default 2, outside the option's range,
//!   so [`DviMode::Auto`] removes the line.
//! * `vga_mode` is read back from Main's resulting `ypbpr` value.
//! * Filters, shadow masks, presets and audio filters are paths relative
//!   to their directory under Main's root (`filters/`, `shadow_masks/`,
//!   `presets/`, `filters_audio/`, `gamma/`); [`list_files`] lists the
//!   choices.
//!
//! Changes take effect when Main restarts (the next core load, or
//! `load_core menu.rbf`), as for every INI option.
//!
//! Cost: none until a menu calls these; reading is a lookup in the parsed
//! INI, writing an edit of the document held by the menu. [`list_files`]
//! walks one directory tree on the SD card when a picker opens (call it
//! on the menu's worker).

use std::path::Path;

use super::ini::{Config, IniDocument, IniError, strtoul32};

/// A typed `MiSTer.ini` option.
pub trait Setting: Sized {
    /// The option's name, lower-case.
    const NAME: &'static str;
    /// The value Main uses, from a parsed INI.
    fn from_config(config: &Config) -> Self;
    /// The text to write; `None` removes the option from the section
    /// (Main's default, e.g. `dvi_mode` "auto").
    fn to_ini(&self) -> Option<String>;
}

/// The value Main uses for `S`.
pub fn get<S: Setting>(config: &Config) -> S {
    S::from_config(config)
}

/// Writes `value` into `section` of `doc`. Returns whether the document
/// changed.
pub fn set<S: Setting>(doc: &mut IniDocument, section: &str, value: &S) -> Result<bool, IniError> {
    match value.to_ini() {
        Some(text) => doc.set(section, S::NAME, &text),
        None => doc.unset(section, S::NAME).map(|n| n > 0),
    }
}

/// Removes `S` from `section`, so earlier sections (or Main's default)
/// apply: "use the global setting" in a per-core menu.
pub fn reset<S: Setting>(doc: &mut IniDocument, section: &str) -> Result<bool, IniError> {
    doc.unset(section, S::NAME).map(|n| n > 0)
}

/// Defines a choice option stored as a number.
macro_rules! choice {
    ($(#[$m:meta])* $ty:ident, $name:literal, $default:ident,
     { $($(#[$vm:meta])* $var:ident = $val:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $ty {
            $($(#[$vm])* $var),+
        }

        impl $ty {
            /// Every choice, in Main's numbering order.
            pub const ALL: &'static [$ty] = &[$($ty::$var),+];

            /// The number written in the INI.
            pub fn value(self) -> u32 {
                match self {
                    $($ty::$var => $val),+
                }
            }

            /// The choice for a number.
            pub fn from_value(v: u32) -> Option<Self> {
                match v {
                    $($val => Some($ty::$var),)+
                    _ => None,
                }
            }
        }

        impl Setting for $ty {
            const NAME: &'static str = $name;
            fn from_config(config: &Config) -> Self {
                config.uint($name).and_then(Self::from_value).unwrap_or($ty::$default)
            }
            fn to_ini(&self) -> Option<String> {
                Some(self.value().to_string())
            }
        }
    };
}

choice!(
    /// `vsync_adjust`: match the HDMI refresh rate to the core's.
    VsyncAdjust, "vsync_adjust", Off, {
        Off = 0,
        /// Pixel clock adjusted to the core's refresh rate.
        Auto = 1,
        /// The same, single-buffered (low latency).
        LowLatency = 2,
    }
);

choice!(
    /// `vscale_mode`: vertical scaling.
    VscaleMode, "vscale_mode", Fit, {
        /// Scale to fit the screen height.
        Fit = 0,
        Integer = 1,
        HalfSteps = 2,
        QuarterSteps = 3,
        /// Integer resolution scaling, core aspect ratio.
        IntegerCoreAspect = 4,
        /// Integer resolution scaling, display aspect ratio.
        IntegerDisplayAspect = 5,
    }
);

choice!(
    /// `vrr_mode`: variable refresh rate.
    VrrMode, "vrr_mode", Off, {
        Off = 0,
        /// From the display's EDID.
        Auto = 1,
        Freesync = 2,
        Vesa = 3,
        /// MiSTer's own VRR (needs `vsync_adjust=0`).
        Mister = 4,
    }
);

choice!(
    /// `hdr`.
    Hdr, "hdr", Off, {
        Off = 0,
        Hlg = 1,
        DciP3 = 2,
    }
);

choice!(
    /// `hdmi_limited`: HDMI color range.
    HdmiLimited, "hdmi_limited", Full, {
        Full = 0,
        /// 16-235.
        Limited = 1,
        /// 16-255, for VGA converters.
        LimitedVga = 2,
    }
);

choice!(
    /// `ntsc_mode`: color encoding of S-Video and composite outputs.
    NtscMode, "ntsc_mode", Ntsc, {
        Ntsc = 0,
        Pal60 = 1,
        PalM = 2,
    }
);

choice!(
    /// `direct_video`: core video timings over HDMI (for DACs).
    DirectVideo, "direct_video", Off, {
        Off = 0,
        On = 1,
        /// For DACs reporting 1024x768.
        Auto = 2,
    }
);

/// `dvi_mode`. Main's default is 2, "auto" (detect a DVI display when
/// `video_mode` is not set either), outside the option's 0-1 range: it is
/// written by removing the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DviMode {
    Hdmi,
    /// No audio over HDMI.
    Dvi,
    Auto,
}

impl Setting for DviMode {
    const NAME: &'static str = "dvi_mode";
    fn from_config(config: &Config) -> Self {
        match config.uint(Self::NAME) {
            Some(0) => DviMode::Hdmi,
            Some(1) => DviMode::Dvi,
            _ => DviMode::Auto,
        }
    }
    fn to_ini(&self) -> Option<String> {
        match self {
            DviMode::Hdmi => Some("0".into()),
            DviMode::Dvi => Some("1".into()),
            DviMode::Auto => None,
        }
    }
}

/// `vga_mode`: the analog output. Read from Main's resulting `ypbpr`
/// value (0 to 4), so an old `ypbpr=1` line shows as [`VgaMode::YPbPr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VgaMode {
    Rgb,
    YPbPr,
    SVideo,
    Cvbs,
    /// For external RGB converters (also forces composite sync on and the
    /// scandoubler off).
    Subcarrier,
}

impl VgaMode {
    pub const ALL: &'static [VgaMode] = &[
        VgaMode::Rgb,
        VgaMode::YPbPr,
        VgaMode::SVideo,
        VgaMode::Cvbs,
        VgaMode::Subcarrier,
    ];

    /// The keyword written in the INI.
    pub fn keyword(self) -> &'static str {
        match self {
            VgaMode::Rgb => "rgb",
            VgaMode::YPbPr => "ypbpr",
            VgaMode::SVideo => "svideo",
            VgaMode::Cvbs => "cvbs",
            VgaMode::Subcarrier => "subcarrier",
        }
    }
}

impl Setting for VgaMode {
    const NAME: &'static str = "vga_mode";
    fn from_config(config: &Config) -> Self {
        match config.uint("ypbpr") {
            Some(1) => VgaMode::YPbPr,
            Some(2) => VgaMode::SVideo,
            Some(3) => VgaMode::Cvbs,
            Some(4) => VgaMode::Subcarrier,
            _ => VgaMode::Rgb,
        }
    }
    fn to_ini(&self) -> Option<String> {
        Some(self.keyword().into())
    }
}

/// Defines an on/off option.
macro_rules! flag {
    ($(#[$m:meta])* $ty:ident, $name:literal) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $ty(pub bool);

        impl Setting for $ty {
            const NAME: &'static str = $name;
            fn from_config(config: &Config) -> Self {
                $ty(config.uint($name).unwrap_or(0) != 0)
            }
            fn to_ini(&self) -> Option<String> {
                Some(if self.0 { "1" } else { "0" }.into())
            }
        }
    };
}

flag!(
    /// `hdmi_audio_96k`: 96 kHz HDMI audio (48 kHz otherwise).
    HdmiAudio96k,
    "hdmi_audio_96k"
);
flag!(
    /// `hdmi_game_mode`: the HDMI "game" content type.
    HdmiGameMode,
    "hdmi_game_mode"
);
flag!(
    /// `composite_sync`: composite sync on the VGA HSync pin.
    CompositeSync,
    "composite_sync"
);
flag!(
    /// `vga_scaler`: the VGA output shows the scaler's picture (needed to
    /// see MiSTerStation on VGA).
    VgaScaler,
    "vga_scaler"
);
flag!(
    /// `vga_sog`: sync on green.
    VgaSog,
    "vga_sog"
);
flag!(
    /// `forced_scandoubler`: always scandouble the VGA output.
    ForcedScandoubler,
    "forced_scandoubler"
);

/// Defines a number option; the range is checked on write by
/// [`super::ini::validate`].
macro_rules! number {
    ($(#[$m:meta])* $ty:ident, $name:literal, $t:ty, $read:ident, $default:expr) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct $ty(pub $t);

        impl Setting for $ty {
            const NAME: &'static str = $name;
            fn from_config(config: &Config) -> Self {
                $ty(config.$read($name).map_or($default, |v| v as $t))
            }
            fn to_ini(&self) -> Option<String> {
                Some(self.0.to_string())
            }
        }
    };
}

number!(
    /// `vscale_border`: vertical border in lines (0-399).
    VscaleBorder,
    "vscale_border",
    u16,
    uint,
    0
);
number!(
    /// `refresh_min`: no vsync adjust or VRR below this rate (0: none).
    RefreshMin,
    "refresh_min",
    f32,
    float,
    0.0
);
number!(
    /// `refresh_max`: no vsync adjust or VRR above this rate (0: none).
    RefreshMax,
    "refresh_max",
    f32,
    float,
    0.0
);
number!(
    /// `video_brightness` (0-100, default 50).
    VideoBrightness,
    "video_brightness",
    u8,
    uint,
    50
);
number!(
    /// `video_contrast` (0-100, default 50).
    VideoContrast,
    "video_contrast",
    u8,
    uint,
    50
);
number!(
    /// `video_saturation` (0-100, default 100).
    VideoSaturation,
    "video_saturation",
    u8,
    uint,
    100
);
number!(
    /// `video_hue` in degrees (0-360).
    VideoHue,
    "video_hue",
    u16,
    uint,
    0
);
number!(
    /// `shmask_mode_default`: shadow mask mode (0-255).
    ShmaskModeDefault,
    "shmask_mode_default",
    u8,
    uint,
    0
);
number!(
    /// `hdr_max_nits` (100-10000, default 1000).
    HdrMaxNits,
    "hdr_max_nits",
    u16,
    uint,
    1000
);
number!(
    /// `hdr_avg_nits` (100-10000, default 250).
    HdrAvgNits,
    "hdr_avg_nits",
    u16,
    uint,
    250
);
number!(
    /// `vrr_vesa_framerate`: VESA VRR base rate (0: the output's).
    VrrVesaFramerate,
    "vrr_vesa_framerate",
    u8,
    uint,
    0
);

/// Defines a file option: a path relative to `$dir` under Main's root,
/// empty for none.
macro_rules! file {
    ($(#[$m:meta])* $ty:ident, $name:literal, $kind:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $ty(pub String);

        impl $ty {
            /// Where the choices are.
            pub const KIND: FileKind = FileKind::$kind;
        }

        impl Setting for $ty {
            const NAME: &'static str = $name;
            fn from_config(config: &Config) -> Self {
                $ty(config.str($name).unwrap_or("").to_owned())
            }
            fn to_ini(&self) -> Option<String> {
                Some(self.0.clone())
            }
        }
    };
}

file!(
    /// `vfilter_default`: horizontal scaler filter.
    VfilterDefault,
    "vfilter_default",
    Filters
);
file!(
    /// `vfilter_vertical_default`: vertical scaler filter.
    VfilterVerticalDefault,
    "vfilter_vertical_default",
    Filters
);
file!(
    /// `vfilter_scanlines_default`: scanlines filter.
    VfilterScanlinesDefault,
    "vfilter_scanlines_default",
    Filters
);
file!(
    /// `vfilter_interlace_default`: interlace filter.
    VfilterInterlaceDefault,
    "vfilter_interlace_default",
    Filters
);
file!(
    /// `shmask_default`: shadow mask.
    ShmaskDefault,
    "shmask_default",
    ShadowMasks
);
file!(
    /// `preset_default`: video preset.
    PresetDefault,
    "preset_default",
    Presets
);
file!(
    /// `afilter_default`: audio filter.
    AfilterDefault,
    "afilter_default",
    AudioFilters
);

/// The directories of [`list_files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// `filters/` (`COEFF_DIR`), `.txt`.
    Filters,
    /// `shadow_masks/`, `.txt`.
    ShadowMasks,
    /// `presets/`, `.ini`.
    Presets,
    /// `filters_audio/`, `.txt`.
    AudioFilters,
    /// `gamma/`, `.txt` (Main has no INI default for it; its OSD only).
    Gamma,
}

impl FileKind {
    /// The directory under Main's root, spelled as the distribution
    /// installs it (exFAT ignores case; Main writes it lower-case).
    pub fn dir(self) -> &'static str {
        match self {
            FileKind::Filters => "Filters",
            FileKind::ShadowMasks => "Shadow_Masks",
            FileKind::Presets => "Presets",
            FileKind::AudioFilters => "Filters_Audio",
            FileKind::Gamma => "Gamma",
        }
    }

    /// The file extension Main's file browser shows.
    pub fn extension(self) -> &'static str {
        match self {
            FileKind::Presets => "ini",
            _ => "txt",
        }
    }
}

/// Deepest directory level [`list_files`] descends to.
const MAX_DEPTH: usize = 4;

/// The files a picker offers for `kind`, relative to its directory under
/// `root_dir` (Main's `getRootDir()`), `/`-separated, sorted
/// case-insensitively. Names Main could not read back from the INI
/// (characters it drops, too long) are left out. Hidden entries are
/// skipped; subdirectories are followed up to 4 levels.
pub fn list_files(root_dir: &Path, kind: FileKind) -> Vec<String> {
    let mut out = Vec::new();
    walk(&root_dir.join(kind.dir()), "", kind, 0, &mut out);
    out.sort_by_key(|s| s.to_ascii_lowercase());
    out
}

fn walk(dir: &Path, prefix: &str, kind: FileKind, depth: usize, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{prefix}{name}");
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth + 1 < MAX_DEPTH {
                walk(&e.path(), &format!("{rel}/"), kind, depth + 1, out);
            }
        } else if Path::new(&name)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case(kind.extension()))
            && super::ini::validate(file_option(kind), &rel).is_ok()
        {
            out.push(rel);
        }
    }
}

/// An option holding files of `kind`, for validation.
fn file_option(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Filters | FileKind::Gamma => VfilterDefault::NAME,
        FileKind::ShadowMasks => ShmaskDefault::NAME,
        FileKind::Presets => PresetDefault::NAME,
        FileKind::AudioFilters => AfilterDefault::NAME,
    }
}

/// `video_gain_offset`: gain and offset of red, green and blue, read as
/// Main does (numbers separated by spaces or commas, missing ones keep
/// their default `1, 0, 1, 0, 1, 0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoGainOffset(pub [f32; 6]);

impl VideoGainOffset {
    /// Main's default.
    pub const DEFAULT: VideoGainOffset = VideoGainOffset([1.0, 0.0, 1.0, 0.0, 1.0, 0.0]);

    /// Main's parse (`video.cpp`): skip spaces and commas, `sscanf("%f")`
    /// each number; text that is not a number is skipped one character at
    /// a time.
    pub fn parse(text: &str) -> Self {
        let mut v = Self::DEFAULT.0;
        let b = text.as_bytes();
        let mut target = 0;
        let mut i = 0;
        while i < b.len() && target < 6 {
            if b[i] == b' ' || b[i] == b',' {
                i += 1;
                continue;
            }
            let (value, used) = scan_float(&b[i..]);
            if used > 0 {
                v[target] = value;
                target += 1;
                i += used;
            } else {
                i += 1;
            }
        }
        VideoGainOffset(v)
    }
}

/// `sscanf("%f%n")`: a decimal float after optional whitespace.
fn scan_float(s: &[u8]) -> (f32, usize) {
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    if i < s.len() && s[i] == b'.' {
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == digits_start || (i == digits_start + 1 && s[digits_start] == b'.') {
        return (0.0, 0);
    }
    if i < s.len() && (s[i] | 0x20) == b'e' {
        let mut k = i + 1;
        if k < s.len() && (s[k] == b'+' || s[k] == b'-') {
            k += 1;
        }
        let exp = k;
        while k < s.len() && s[k].is_ascii_digit() {
            k += 1;
        }
        if k > exp {
            i = k;
        }
    }
    let text = std::str::from_utf8(&s[start..i]).unwrap_or("0");
    (text.parse().unwrap_or(0.0), i)
}

impl Setting for VideoGainOffset {
    const NAME: &'static str = "video_gain_offset";
    fn from_config(config: &Config) -> Self {
        Self::parse(config.str(Self::NAME).unwrap_or(""))
    }
    fn to_ini(&self) -> Option<String> {
        let v: Vec<String> = self.0.iter().map(|x| x.to_string()).collect();
        Some(v.join(","))
    }
}

/// The 15 preset output modes of `video_mode` (`vmodes` in `video.cpp`).
pub const VIDEO_MODE_PRESETS: [&str; 15] = [
    "1280x720@60",
    "1024x768@60",
    "720x480@60",
    "720x576@50",
    "1280x1024@60",
    "800x600@60",
    "640x480@60",
    "1280x720@50",
    "1920x1080@60",
    "1920x1080@50",
    "1366x768@60",
    "1024x600@60",
    "1920x1440@60",
    "2048x1536@60",
    "2560x1440@60",
];

/// The flags that can follow a `video_mode` (`parse_custom_video_mode`),
/// as the last occurrence of each leaves them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VideoFlags {
    /// `+hsync` / `-hsync`.
    pub hsync_positive: Option<bool>,
    /// `+vsync` / `-vsync`.
    pub vsync_positive: Option<bool>,
    /// `cvtrb` (true, Main's default) / `cvt` (false): blanking of a
    /// calculated mode.
    pub reduced_blanking: Option<bool>,
    /// `pr`: pixel repetition.
    pub pixel_repetition: bool,
}

impl VideoFlags {
    fn write(&self, out: &mut String) {
        if let Some(p) = self.hsync_positive {
            out.push_str(if p { ",+hsync" } else { ",-hsync" });
        }
        if let Some(p) = self.vsync_positive {
            out.push_str(if p { ",+vsync" } else { ",-vsync" });
        }
        if let Some(rb) = self.reduced_blanking {
            out.push_str(if rb { ",cvtrb" } else { ",cvt" });
        }
        if self.pixel_repetition {
            out.push_str(",pr");
        }
    }
}

/// A `video_mode` value, as `parse_custom_video_mode` classifies it.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoMode {
    /// Not set: Main uses the display's native mode (and may detect DVI).
    Auto,
    /// A preset number ([`VIDEO_MODE_PRESETS`]); Main uses 0 for numbers
    /// past the table.
    Preset(u32, VideoFlags),
    /// `width,height,refresh[,flags]`: CVT timings computed by Main.
    Calculated {
        width: u32,
        height: u32,
        refresh: f64,
        flags: VideoFlags,
    },
    /// `hact,hfp,hs,hbp,vact,vfp,vs,vbp,pclk_khz[,hpol,vpol]` (9 or 11
    /// numbers), or 21 and more raw values (timings and PLL).
    Custom(Vec<u32>, VideoFlags),
    /// Text Main rejects ("Invalid video_mode" error, default mode used).
    Invalid(String),
}

impl VideoMode {
    /// `parse_custom_video_mode`'s classification.
    pub fn parse(text: &str) -> Self {
        if text.is_empty() {
            return VideoMode::Auto;
        }
        // strtok_r(",") drops empty tokens
        let tokens: Vec<&str> = text.split(',').filter(|t| !t.is_empty()).take(32).collect();
        let mut values = Vec::new();
        for t in &tokens {
            let (v, used) = strtoul32(t.as_bytes());
            if used != t.len() {
                break;
            }
            values.push(v);
        }
        let mut cnt = values.len();
        let mut refresh = None;
        if cnt == 2
            && tokens.len() > 2
            && let Some(f) = strtod_whole(tokens[2])
        {
            refresh = Some(f);
            cnt = 3;
        }
        let mut flags = VideoFlags::default();
        for flag in &tokens[cnt..] {
            let is = |s: &str| flag.eq_ignore_ascii_case(s);
            if is("+vsync") {
                flags.vsync_positive = Some(true);
            } else if is("-vsync") {
                flags.vsync_positive = Some(false);
            } else if is("+hsync") {
                flags.hsync_positive = Some(true);
            } else if is("-hsync") {
                flags.hsync_positive = Some(false);
            } else if is("cvt") {
                flags.reduced_blanking = Some(false);
            } else if is("cvtrb") {
                flags.reduced_blanking = Some(true);
            } else if is("pr") {
                flags.pixel_repetition = true;
            } else {
                return VideoMode::Invalid(text.to_owned());
            }
        }
        match cnt {
            1 => VideoMode::Preset(values[0], flags),
            3 => VideoMode::Calculated {
                width: values[0],
                height: values[1],
                refresh: refresh.unwrap_or(f64::from(values.get(2).copied().unwrap_or(0))),
                flags,
            },
            9 | 11 => VideoMode::Custom(values[..cnt].to_vec(), flags),
            n if n >= 21 => VideoMode::Custom(values[..cnt].to_vec(), flags),
            _ => VideoMode::Invalid(text.to_owned()),
        }
    }

    /// The INI text; `None` for [`VideoMode::Auto`] (the line is removed).
    pub fn to_text(&self) -> Option<String> {
        let mut out = String::new();
        match self {
            VideoMode::Auto => return None,
            VideoMode::Preset(n, flags) => {
                out = n.to_string();
                flags.write(&mut out);
            }
            VideoMode::Calculated {
                width,
                height,
                refresh,
                flags,
            } => {
                out = format!("{width},{height},{refresh}");
                flags.write(&mut out);
            }
            VideoMode::Custom(values, flags) => {
                let v: Vec<String> = values.iter().map(u32::to_string).collect();
                out.push_str(&v.join(","));
                flags.write(&mut out);
            }
            VideoMode::Invalid(text) => out.clone_from(text),
        }
        Some(out)
    }

    /// Whether Main accepts it without an error (and, for a preset, uses
    /// that preset).
    pub fn is_valid(&self) -> bool {
        match self {
            VideoMode::Preset(n, _) => (*n as usize) < VIDEO_MODE_PRESETS.len(),
            VideoMode::Calculated {
                width,
                height,
                refresh,
                ..
            } => *width > 0 && *height > 0 && refresh.is_finite() && *refresh > 0.0,
            VideoMode::Invalid(_) => false,
            _ => true,
        }
    }
}

/// `strtod` that must consume the whole token.
fn strtod_whole(t: &str) -> Option<f64> {
    let trimmed = t.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("inf") || lower.contains("nan") || lower.contains('x') {
        return None;
    }
    trimmed.parse::<f64>().ok()
}

/// Defines a `video_mode*` option.
macro_rules! video_mode_option {
    ($(#[$m:meta])* $ty:ident, $name:literal) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $ty(pub VideoMode);

        impl Setting for $ty {
            const NAME: &'static str = $name;
            fn from_config(config: &Config) -> Self {
                $ty(VideoMode::parse(config.str($name).unwrap_or("")))
            }
            fn to_ini(&self) -> Option<String> {
                self.0.to_text()
            }
        }
    };
}

video_mode_option!(
    /// `video_mode`: the HDMI output mode.
    VideoModeSetting,
    "video_mode"
);
video_mode_option!(
    /// `video_mode_ntsc`: base mode for 60 Hz cores with `vsync_adjust`.
    VideoModeNtsc,
    "video_mode_ntsc"
);
video_mode_option!(
    /// `video_mode_pal`: base mode for 50 Hz cores with `vsync_adjust`.
    VideoModePal,
    "video_mode_pal"
);

/// Writes a `video_mode*` option, refusing modes Main would reject or
/// replace (presets past the table, empty calculated modes).
pub fn set_video_mode<S: Setting + VideoModeOption>(
    doc: &mut IniDocument,
    section: &str,
    value: &S,
) -> Result<bool, IniError> {
    let mode = value.mode();
    if !matches!(mode, VideoMode::Auto) && !mode.is_valid() {
        return Err(IniError::InvalidValue {
            name: "VIDEO_MODE",
            value: mode.to_text().unwrap_or_default(),
            reason: "is not a mode Main accepts".into(),
        });
    }
    set(doc, section, value)
}

/// The `video_mode*` settings.
pub trait VideoModeOption {
    fn mode(&self) -> &VideoMode;
}

impl VideoModeOption for VideoModeSetting {
    fn mode(&self) -> &VideoMode {
        &self.0
    }
}
impl VideoModeOption for VideoModeNtsc {
    fn mode(&self) -> &VideoMode {
        &self.0
    }
}
impl VideoModeOption for VideoModePal {
    fn mode(&self) -> &VideoMode {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::super::ini::{ParseContext, parse};
    use super::*;

    fn cfg(text: &str) -> Config {
        let r = parse(Some(text.as_bytes()), &ParseContext::menu(None));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        r.config
    }

    fn doc(text: &str) -> IniDocument {
        IniDocument::from_bytes(text.as_bytes()).unwrap()
    }

    #[test]
    fn choices_read_and_write() {
        let c = cfg(
            "[MiSTer]\nvsync_adjust=2\nvscale_mode=5\nvrr_mode=4\nhdr=1\nhdmi_limited=2\n\
                     ntsc_mode=1\ndirect_video=2\n",
        );
        assert_eq!(get::<VsyncAdjust>(&c), VsyncAdjust::LowLatency);
        assert_eq!(get::<VscaleMode>(&c), VscaleMode::IntegerDisplayAspect);
        assert_eq!(get::<VrrMode>(&c), VrrMode::Mister);
        assert_eq!(get::<Hdr>(&c), Hdr::Hlg);
        assert_eq!(get::<HdmiLimited>(&c), HdmiLimited::LimitedVga);
        assert_eq!(get::<NtscMode>(&c), NtscMode::Pal60);
        assert_eq!(get::<DirectVideo>(&c), DirectVideo::Auto);
        let d = Config::defaults();
        assert_eq!(get::<VsyncAdjust>(&d), VsyncAdjust::Off);
        assert_eq!(VscaleMode::ALL.len(), 6);
        assert_eq!(VrrMode::from_value(3), Some(VrrMode::Vesa));
        assert_eq!(VrrMode::from_value(5), None);

        let mut x = doc("[MiSTer]\nvscale_mode=0  ; scaling\n");
        assert!(set(&mut x, "MiSTer", &VscaleMode::Integer).unwrap());
        assert!(!set(&mut x, "MiSTer", &VscaleMode::Integer).unwrap());
        set(&mut x, "SNES", &VsyncAdjust::Auto).unwrap();
        assert_eq!(
            String::from_utf8(x.to_bytes()).unwrap(),
            "[MiSTer]\nvscale_mode=1  ; scaling\n\n[SNES]\nvsync_adjust=1\n"
        );
        assert!(reset::<VsyncAdjust>(&mut x, "SNES").unwrap());
        assert!(!reset::<VsyncAdjust>(&mut x, "SNES").unwrap());
    }

    #[test]
    fn dvi_and_vga_modes() {
        assert_eq!(get::<DviMode>(&Config::defaults()), DviMode::Auto);
        assert_eq!(get::<DviMode>(&cfg("[MiSTer]\ndvi_mode=1\n")), DviMode::Dvi);
        let mut x = doc("[MiSTer]\ndvi_mode=1\n");
        set(&mut x, "MiSTer", &DviMode::Hdmi).unwrap();
        assert_eq!(x.get("MiSTer", "dvi_mode").as_deref(), Some("0"));
        set(&mut x, "MiSTer", &DviMode::Auto).unwrap();
        let c = parse(Some(&x.to_bytes()), &ParseContext::menu(None)).config;
        assert_eq!(get::<DviMode>(&c), DviMode::Auto);

        assert_eq!(get::<VgaMode>(&Config::defaults()), VgaMode::Rgb);
        assert_eq!(get::<VgaMode>(&cfg("[MiSTer]\nypbpr=1\n")), VgaMode::YPbPr);
        assert_eq!(
            get::<VgaMode>(&cfg("[MiSTer]\nvga_mode=SVideo\n")),
            VgaMode::SVideo
        );
        let mut x = doc("[MiSTer]\nypbpr=1\n");
        set(&mut x, "MiSTer", &VgaMode::Subcarrier).unwrap();
        let c = parse(Some(&x.to_bytes()), &ParseContext::menu(None)).config;
        assert_eq!(get::<VgaMode>(&c), VgaMode::Subcarrier);
        assert_eq!(get::<CompositeSync>(&c), CompositeSync(true));
    }

    #[test]
    fn flags_numbers_and_files() {
        let c = cfg(
            "[MiSTer]\nhdmi_audio_96k=1\nvga_scaler=1\nvscale_border=12\nrefresh_min=47.5\n\
                     video_hue=90\nafilter_default=Low Pass/arcade.txt\n",
        );
        assert_eq!(get::<HdmiAudio96k>(&c), HdmiAudio96k(true));
        assert_eq!(get::<VgaScaler>(&c), VgaScaler(true));
        assert_eq!(get::<VgaSog>(&c), VgaSog(false));
        assert_eq!(get::<VscaleBorder>(&c), VscaleBorder(12));
        assert_eq!(get::<RefreshMin>(&c), RefreshMin(47.5));
        assert_eq!(get::<VideoHue>(&c), VideoHue(90));
        assert_eq!(get::<VideoSaturation>(&c), VideoSaturation(100));
        assert_eq!(get::<HdrMaxNits>(&c), HdrMaxNits(1000));
        assert_eq!(
            get::<AfilterDefault>(&c),
            AfilterDefault("Low Pass/arcade.txt".into())
        );
        assert_eq!(get::<VfilterDefault>(&c), VfilterDefault(String::new()));

        let mut x = doc("[MiSTer]\n");
        set(&mut x, "MiSTer", &HdmiGameMode(true)).unwrap();
        set(&mut x, "MiSTer", &RefreshMax(60.5)).unwrap();
        set(&mut x, "MiSTer", &VideoBrightness(55)).unwrap();
        set(&mut x, "MiSTer", &ShmaskDefault("Mask/Squished.txt".into())).unwrap();
        assert_eq!(
            String::from_utf8(x.to_bytes()).unwrap(),
            "[MiSTer]\nhdmi_game_mode=1\nrefresh_max=60.5\nvideo_brightness=55\n\
             shmask_default=Mask/Squished.txt\n"
        );
        // ranges are checked
        assert!(set(&mut x, "MiSTer", &VideoBrightness(101)).is_err());
        assert!(set(&mut x, "MiSTer", &VscaleBorder(400)).is_err());
        assert!(set(&mut x, "MiSTer", &RefreshMin(f32::NAN)).is_err());
        assert!(set(&mut x, "MiSTer", &AfilterDefault("a'b.txt".into())).is_err());
        assert!(set(&mut x, "MiSTer", &HdrAvgNits(99)).is_err());
    }

    #[test]
    fn gain_offset_as_main_reads_it() {
        assert_eq!(
            VideoGainOffset::parse("1, 0, 1, 0, 1, 0"),
            VideoGainOffset::DEFAULT
        );
        assert_eq!(
            VideoGainOffset::parse(" -1, 1, -1, 1, -1, 1").0,
            [-1.0, 1.0, -1.0, 1.0, -1.0, 1.0]
        );
        assert_eq!(
            VideoGainOffset::parse("1.5,-0.1").0,
            [1.5, -0.1, 1.0, 0.0, 1.0, 0.0]
        );
        // garbage is skipped one character at a time
        assert_eq!(VideoGainOffset::parse("x2").0[0], 2.0);
        assert_eq!(VideoGainOffset::parse("").0, VideoGainOffset::DEFAULT.0);
        assert_eq!(
            get::<VideoGainOffset>(&Config::defaults()),
            VideoGainOffset::DEFAULT
        );
        let mut x = doc("[MiSTer]\nvideo_gain_offset=1,0,1,0,1,0\n");
        set(
            &mut x,
            "MiSTer",
            &VideoGainOffset([1.5, -0.1, 1.3, -0.15, 0.9, 0.05]),
        )
        .unwrap();
        assert_eq!(
            x.get("MiSTer", "video_gain_offset").as_deref(),
            Some("1.5,-0.1,1.3,-0.15,0.9,0.05")
        );
    }

    #[test]
    fn video_modes_classified_as_main() {
        let none = VideoFlags::default();
        assert_eq!(VideoMode::parse(""), VideoMode::Auto);
        assert_eq!(VideoMode::parse("8"), VideoMode::Preset(8, none));
        assert_eq!(VideoMode::parse("0x8"), VideoMode::Preset(8, none));
        assert_eq!(
            VideoMode::parse("1920,1200,60"),
            VideoMode::Calculated {
                width: 1920,
                height: 1200,
                refresh: 60.0,
                flags: none
            }
        );
        let m = VideoMode::parse("1920,1080,59.94,cvt");
        assert_eq!(
            m,
            VideoMode::Calculated {
                width: 1920,
                height: 1080,
                refresh: 59.94,
                flags: VideoFlags {
                    reduced_blanking: Some(false),
                    ..none
                }
            }
        );
        assert_eq!(m.to_text().as_deref(), Some("1920,1080,59.94,cvt"));
        let m = VideoMode::parse("1280,110,40,220,720,5,5,20,74250,+hsync,-vsync");
        let VideoMode::Custom(v, f) = &m else {
            panic!("{m:?}")
        };
        assert_eq!(v.len(), 9);
        assert_eq!(f.hsync_positive, Some(true));
        assert_eq!(f.vsync_positive, Some(false));
        assert_eq!(
            m.to_text().as_deref(),
            Some("1280,110,40,220,720,5,5,20,74250,+hsync,-vsync")
        );
        // spaces before numbers are skipped by strtoul, empty tokens dropped
        assert_eq!(
            VideoMode::parse("1280, 110,,40,220,720,5,5,20,74250")
                .to_text()
                .unwrap(),
            "1280,110,40,220,720,5,5,20,74250"
        );
        assert!(
            matches!(VideoMode::parse("1,2,3,4,5,6,7,8,9,1,0"), VideoMode::Custom(v, _) if v.len() == 11)
        );
        assert!(
            matches!(VideoMode::parse(&vec!["1"; 21].join(",")), VideoMode::Custom(v, _) if v.len() == 21)
        );
        // what Main rejects
        assert!(matches!(VideoMode::parse("1,2"), VideoMode::Invalid(_)));
        assert!(matches!(VideoMode::parse("8,bogus"), VideoMode::Invalid(_)));
        assert!(matches!(
            VideoMode::parse("8, +hsync"),
            VideoMode::Invalid(_)
        ));
        assert!(matches!(
            VideoMode::parse("1,2,3,4,5"),
            VideoMode::Invalid(_)
        ));
        assert!(!VideoMode::parse("15").is_valid());
        assert!(VideoMode::parse("14,pr").is_valid());
        assert_eq!(VIDEO_MODE_PRESETS[8], "1920x1080@60");

        let c = cfg("[MiSTer]\nvideo_mode=8\nvideo_mode_pal=9\n");
        assert_eq!(get::<VideoModeSetting>(&c).0, VideoMode::Preset(8, none));
        assert_eq!(get::<VideoModePal>(&c).0, VideoMode::Preset(9, none));
        assert_eq!(get::<VideoModeNtsc>(&c).0, VideoMode::Auto);

        let mut x = doc("[MiSTer]\n;video_mode=0\n");
        set_video_mode(
            &mut x,
            "MiSTer",
            &VideoModeSetting(VideoMode::Preset(9, none)),
        )
        .unwrap();
        assert_eq!(x.get("MiSTer", "video_mode").as_deref(), Some("9"));
        assert!(
            set_video_mode(
                &mut x,
                "MiSTer",
                &VideoModeSetting(VideoMode::Preset(20, none))
            )
            .is_err()
        );
        set_video_mode(&mut x, "MiSTer", &VideoModeSetting(VideoMode::Auto)).unwrap();
        assert_eq!(x.get("MiSTer", "video_mode"), None);
    }

    #[test]
    fn file_pickers() {
        let t = tempfile::tempdir().unwrap();
        let w = |p: &str| {
            let p = t.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        };
        w("Filters/Scanlines/Scan 25.txt");
        w("Filters/blur.TXT");
        w("Filters/readme.md");
        w("Filters/.hidden.txt");
        w("Filters/Bad 'quote'.txt");
        w("Presets/Core Specific/Game Boy.ini");
        w("Presets/Core Specific/Game & Watch.ini");
        w("Filters_Audio/a/b/c/d/deep.txt");
        assert_eq!(
            list_files(t.path(), FileKind::Filters),
            ["blur.TXT", "Scanlines/Scan 25.txt"]
        );
        assert_eq!(
            list_files(t.path(), VfilterDefault::KIND),
            list_files(t.path(), FileKind::Filters)
        );
        assert_eq!(
            list_files(t.path(), PresetDefault::KIND),
            ["Core Specific/Game Boy.ini"]
        );
        assert!(list_files(t.path(), FileKind::AudioFilters).is_empty());
        assert!(list_files(t.path(), FileKind::Gamma).is_empty());
    }
}
