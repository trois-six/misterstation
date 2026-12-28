//! MiSTer FPGA integration (not part of ES).
//!
//! MiSTerStation runs as a plain Linux process next to `Main_MiSTer` on the
//! DE10-Nano. It shows its UI in the Linux framebuffer (`/dev/fb0`) that
//! Main can route to the video output through the FPGA scaler, and it
//! launches games by asking Main to load a core through the
//! `/dev/MiSTer_cmd` FIFO.
//!
//! * [`command`]: typed writer for `/dev/MiSTer_cmd`.
//! * [`compositor`]: MiSTerStation's own menu core, whose FPGA composes
//!   the UI and the videos (detection, descriptor table, video layer);
//!   [`menu_core`]: that core loaded by itself when the official menu runs.
//! * [`framebuffer`]: taking and giving back the screen on the menu core
//!   (virtual keyboard, F9/F12, `fb_cmd1`, console mode).
//! * [`mgl`]: MGL documents as Main parses them.
//! * [`cores`]: installed cores, date-suffixed `.rbf` lookup;
//!   [`core_browser`]: Main's Cores menu (the installed cores, MGL files,
//!   `_@Favorites`) listed as systems; [`favorites`]: Main's `_@Favorites`
//!   shared with ES's favorite flag; [`core_variants`]: the other builds
//!   of a system's core installed (RetroAchievements, unstable, Dual
//!   SDRAM, Y/C, LLAPI, compatible cores).
//! * [`game_drives`]: a system's games folders on the merged USB drives
//!   and network shares (Batocera's merged drives), [`fs_probe`]: the
//!   drives' file systems and ids, [`mounts`]: the mount table.
//! * [`spec`]: the `<mister>` element of `es_systems.cfg`;
//!   [`catalogue`]: the systems catalogue, its revisions installed from
//!   UPDATES and its consistency rules (feature `mister-system`).
//! * [`romsets`]: Neo Geo ROM sets (zips and folders) named by the core's
//!   `romsets.xml`, listed as games.
//! * [`launcher`]: the MiSTer equivalent of `FileData::launchGame` and the
//!   wait for the return to the menu core.
//! * [`power`]: reboot and power-off through BusyBox init.
//! * [`sinden`]: what a light gun game on a core's Sinden build needs
//!   (its settings name, the gun's input maps and the core's gun options).
//! * [`unpack`]: zipped games: the member Main loads from a cartridge
//!   zip, disc archives unpacked in place on their first launch.
//! * [`system`]: native MiSTer Linux system integration (system menus'
//!   foundations; feature `mister-system`).
//!
//! The full launch/return sequence is documented in `docs/MISTER.md`.

pub mod arcade_roms;
pub mod arcade_versions;
pub mod bios;
#[cfg(any(feature = "mister-system", test))]
pub mod catalogue;
pub mod command;
pub mod compositor;
pub mod core_browser;
pub mod core_variants;
pub mod cores;
pub mod crt;
pub mod disk_layout;
pub mod favorites;
pub mod fb_pages;
pub mod framebuffer;
pub mod fs_probe;
pub mod game_drives;
pub mod launcher;
pub mod light_gun;
pub mod menu_core;
pub mod mgl;
pub mod mounts;
pub mod osd;
pub mod power;
pub mod romsets;
pub mod spec;
mod sys;
#[cfg(any(feature = "mister-system", test))]
pub mod system;
pub mod unpack;
pub mod zip_library;

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Well-known paths shared with `Main_MiSTer`.
pub mod paths {
    /// Command FIFO created by Main (`input.cpp`, `CMD_FIFO`).
    pub const CMD_FIFO: &str = "/dev/MiSTer_cmd";
    /// Name of the running core, written by Main on every start
    /// (`user_io.cpp`, `SetUARTMode`).
    pub const CORENAME: &str = "/tmp/CORENAME";
    /// Core name of the menu core (`is_menu()` compares with it).
    pub const MENU_CORE_NAME: &str = "MENU";
    /// `MiSTer_fb` kernel driver: `"<format> <rb> <width> <height> <stride>"`.
    pub const FB_MODE: &str = "/sys/module/MiSTer_fb/parameters/mode";
    /// `MiSTer_fb` kernel driver: incremented on every mode change.
    pub const FB_RES_COUNT: &str = "/sys/module/MiSTer_fb/parameters/res_count";
    /// Main storage (`getStorageDir(0)`).
    pub const MEDIA_FAT: &str = "/media/fat";
    /// Where MiSTerStation writes the MGL files it launches.
    pub const MGL_DIR: &str = "/tmp/misterstation";
    /// Main's memory cards and save RAM (`SAVE_DIR`), by core.
    pub const SAVES: &str = "/media/fat/saves";
}

/// Errors of the MiSTer platform layer.
#[derive(Debug)]
pub enum MisterError {
    /// An I/O operation failed; `context` says what was attempted.
    Io { context: String, source: io::Error },
    /// `/dev/MiSTer_cmd` exists but Main is not reading it (restarting or
    /// not running).
    NoReader,
    /// Not running on a MiSTer (no FIFO / no `MiSTer_fb` driver).
    NotMister(String),
    /// A command cannot be expressed on one FIFO line (Main reads at most
    /// 1023 bytes per command and splits nothing).
    InvalidCommand(String),
    /// Main did not do what was asked in time.
    Timeout(String),
    /// The `<mister>` spec has no slot for this file extension.
    NoSlot { system: String, path: PathBuf },
    /// The core (`.rbf`) the spec names is not installed.
    CoreNotFound(String),
    /// Invalid `<mister>` element in `es_systems.cfg`.
    InvalidSpec(String),
    /// The operation needs the menu core but another core is running.
    NotOnMenu(String),
    /// An MGL document cannot be produced for these values.
    InvalidMgl(String),
    /// A system update replaced Main_MiSTer or its menu core: no core may
    /// load until the system restarts.
    RebootPending,
}

impl MisterError {
    pub(crate) fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }
}

impl fmt::Display for MisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { context, source } => write!(f, "{context}: {source}"),
            Self::NoReader => write!(f, "Main_MiSTer is not reading {}", paths::CMD_FIFO),
            Self::NotMister(why) => write!(f, "not running on MiSTer: {why}"),
            Self::InvalidCommand(why) => write!(f, "invalid MiSTer command: {why}"),
            Self::Timeout(what) => write!(f, "timed out waiting for {what}"),
            Self::NoSlot { system, path } => write!(
                f,
                "system \"{system}\" has no MiSTer slot for \"{}\"",
                path.display()
            ),
            Self::CoreNotFound(rbf) => write!(f, "core \"{rbf}\" is not installed"),
            Self::InvalidSpec(why) => write!(f, "invalid <mister> element: {why}"),
            Self::NotOnMenu(core) => write!(f, "core \"{core}\" is running, not the menu core"),
            Self::InvalidMgl(why) => write!(f, "cannot write MGL: {why}"),
            Self::RebootPending => write!(f, "a system update needs a restart first"),
        }
    }
}

impl std::error::Error for MisterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// `Result` of the MiSTer platform layer.
pub type Result<T> = std::result::Result<T, MisterError>;
