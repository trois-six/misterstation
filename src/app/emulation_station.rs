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
