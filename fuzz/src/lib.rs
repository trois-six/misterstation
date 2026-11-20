//! What the fuzz targets share: a working folder of their own, made the
//! home folder (`~/.emulationstation` in it), where each input is written
//! as the file the parser reads.
//!
//! The folder is `$MISTERSTATION_FUZZ_DIR/<target>-<pid>` (`scripts/fuzz.sh`
//! points it into `target/fuzz/work` and removes it afterwards), or under
//! the system's temporary folder.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use misterstation::core::utils::file_system_util;

/// The working folder of this process, made the home folder on first use.
pub fn home(target: &str) -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let base = std::env::var_os("MISTERSTATION_FUZZ_DIR").map_or_else(
            || std::env::temp_dir().join("misterstation-fuzz"),
            PathBuf::from,
        );
        // (absolute: the shells of `launch_command` run elsewhere)
        let base = std::path::absolute(base).expect("fuzz working folder");
        let dir = base.join(format!("{target}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".emulationstation")).expect("fuzz working folder");
        file_system_util::set_home_path(dir.to_str().expect("UTF-8 working folder"));
        dir
    })
}

/// `~/.emulationstation` of [`home`].
pub fn es_dir(target: &str) -> PathBuf {
    home(target).join(".emulationstation")
}

/// Writes `data` to `path` (the parsers read files, as at a real start).
pub fn write(path: &Path, data: &[u8]) {
    std::fs::write(path, data).expect("write the input");
}

/// The repository root (fixtures, resources).
pub fn repo() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

/// `path` as a string (the crate's paths are ES's strings).
pub fn str_path(path: &Path) -> &str {
    path.to_str().expect("UTF-8 path")
}
