//! Port of `es-app/src/EmulationStation.h`: version numbers and strings.

// These numbers and strings need to be manually updated for a new version.
// Do this version number update as the very last commit for the new release version.
pub const PROGRAM_VERSION_MAJOR: u32 = 2;
pub const PROGRAM_VERSION_MINOR: u32 = 12;
pub const PROGRAM_VERSION_MAINTENANCE: u32 = 0;
pub const PROGRAM_VERSION_STRING: &str = "2.12.0rp-dev";

/// `PROGRAM_BUILT_STRING` (`__DATE__ " - " __TIME__`): the build date and
/// time, provided by `build.rs` in the same `Mmm dd yyyy - hh:mm:ss` format.
pub const PROGRAM_BUILT_STRING: &str = env!("MISTERSTATION_BUILT_STRING");

pub const RESOURCE_VERSION_STRING: &str = "2,12,0\0";

/// MiSTerStation's own version (not in ES), shown in the main menu's footer
/// in place of ES's: the crate version and the commit it is built from,
/// e.g. `0.1.0-a421662`. ES's version strings above stay what other
/// programs see (the ScreenScraper software name, the web API, the log).
pub const MISTERSTATION_VERSION_STRING: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    "-",
    env!("MISTERSTATION_GIT_SHA")
);
