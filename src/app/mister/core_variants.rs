//! `mister::core_variants`: not an ES file (platform layer).
//!
//! The other builds of a system's core that Update_All's databases install
//! next to the official one, found from the files on the card and offered
//! per system and per game (Degauss's core versions and launch cores,
//! re-implemented from its documented behavior). With `_Console/NES` as
//! the system's core:
//!
//! | Variant | File |
//! |---|---|
//! | Standard | `_Console/NES_<date>.rbf` (a MiSTer-DB9 build `NES_<date>_<hash>_DB9.rbf` is one too) |
//! | RetroAchievements | `_RA_Cores/Cores/NES.rbf`, launched under the set name `RA_<set>` in the core's own folder (`same_dir`), which `MiSTer.ini`'s `[RA_*]` section gives the RetroAchievements Main (Update_All's RA cores database and its launchers) |
//! | Unstable | the newest `_Unstable/NES_unstable_<date>_<hash>.rbf` |
//! | Dual SDRAM | `_Console (Dual SDRAM)/NES_<date>.rbf`, else `_Console/NES_DualSDRAM_<date>.rbf` |
//! | Dual SDRAM unstable | `_Unstable/NES_DualSDRAM_unstable_<date>_<hash>.rbf` |
//! | Y/C | `_YCConsole/NESYC2_<date>.rbf`, else `_YCConsole/NESYC_<date>.rbf` |
//! | LLAPI | `_LLAPI/NES_LLAPI_<date>.rbf` |
//! | A `<core>` of the system (`spec::CompatCore`) | its `rbf`, at its `minbuild` or newer |
//!
//! Each variant is the newest file of exactly its name (a longer name,
//! `N64_80MHz` beside `N64`, is another core), written as the reference
//! Main loads that file with ([`mgl::pinned_reference_in`]).
//!
//! The choice (`""` for AUTO) is a variant's id. AUTO takes the standard
//! build, or the RetroAchievements one with RETROACHIEVEMENTS FIRST, the
//! other one when the preferred one is not installed, then the first
//! installed `<core>`; never an unstable build. An explicit choice that is
//! not installed is an error before the launch, never another core.
//!
//! Cost: nothing until a menu offering the variants opens or a game is
//! launched in MiSTer mode. Each folder is listed once and kept while its
//! modification time does not change (one `stat` per folder and use: a
//! file added or removed in a FAT or exFAT folder changes it); a menu
//! lists the 7 folders of a system's variants at most (the folders shared
//! by the systems only once), a launch the folders it needs: one for an
//! explicit choice or AUTO with the preferred build installed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use super::cores;
use super::mgl;
use super::spec::{LaunchMode, MisterSpec};
use super::{MisterError, Result};

/// The standard build's id.
pub const STANDARD: &str = "standard";
/// The RetroAchievements build's id.
pub const RETROACHIEVEMENTS: &str = "ra";
/// The newest unstable build's id.
pub const UNSTABLE: &str = "unstable";
/// The Dual SDRAM build's id.
pub const DUAL_SDRAM: &str = "dualsdram";
/// The newest unstable Dual SDRAM build's id.
pub const DUAL_SDRAM_UNSTABLE: &str = "dualsdram-unstable";
/// The Y/C build's id.
pub const YC: &str = "yc";
/// The LLAPI build's id.
pub const LLAPI: &str = "llapi";

/// The key of the choice in the system configuration store:
/// `<system>.corevariant`, `<system>["<file>"].corevariant` (`""` or
/// `auto`: AUTO).
pub const CHOICE_KEY: &str = "corevariant";
/// The setting of AUTO's order (`es_settings.cfg`): [`PREFER_STANDARD`]
/// (the default) or [`PREFER_RETROACHIEVEMENTS`].
pub const PREFERENCE_SETTING: &str = "MiSTerCorePreference";
/// STANDARD FIRST.
pub const PREFER_STANDARD: &str = "standard";
/// RETROACHIEVEMENTS FIRST.
pub const PREFER_RETROACHIEVEMENTS: &str = "retroachievements";

/// Where the RetroAchievements cores are installed (Update_All's database,
/// odelot's releases).
pub const RA_CORES_DIR: &str = "_RA_Cores/Cores";
/// The unstable nightly builds' folder.
pub const UNSTABLE_DIR: &str = "_Unstable";
/// The LLAPI builds' folder.
pub const LLAPI_DIR: &str = "_LLAPI";
/// The set name prefix of a RetroAchievements launch (`MiSTer.ini`'s
/// `[RA_*]` section matches it).
pub const RA_SETNAME_PREFIX: &str = "RA_";

/// FAT and exFAT keep modification times to 2 seconds: a listing made
/// within 2 seconds of the folder's time may have missed a change.
const FAT_TIME_STEP: Duration = Duration::from_secs(2);

/// What a variant is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Standard,
    RetroAchievements,
    Unstable,
    DualSdram,
    DualSdramUnstable,
    Yc,
    Llapi,
    /// A `<core>` of the system.
    Compatible,
}

/// An installed build of a system's core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// Its id: one of the constants above, or a `<core>`'s `rbf`.
    pub id: String,
    pub kind: Kind,
    /// The `<rbf>` reference that loads exactly this file.
    pub rbf: String,
    /// Its build date (`YYYYMMDD`), when its name has one.
    pub build: Option<u32>,
    /// For [`Kind::Compatible`]: its index in [`MisterSpec::cores`].
    pub core: Option<usize>,
}

/// Whether the system's games are launched through MGLs naming its core,
/// the launches variants apply to.
#[must_use]
pub fn applies_to(spec: &MisterSpec) -> bool {
    spec.mode == LaunchMode::Mgl && spec.rbf.is_some() && spec.browse.is_none()
}

/// A build date in a core file name (`NES_20261116.rbf`,
/// `NES_unstable_20261116_1071c5.rbf`: `20261116`), Main's date code read
/// as `YYYYMMDD`.
#[must_use]
pub fn build_date(file_name: &str) -> Option<u32> {
    let (_, code) = cores::split_core_name(file_name);
    let code = code?.get(..6)?;
    if !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    code.parse::<u32>().ok().map(|c| 20_000_000 + c)
}

/// `dir/Name` split at its last `/`.
fn split(reference: &str) -> (&str, &str) {
    match reference.rfind('/') {
        Some(i) => (&reference[..i], &reference[i + 1..]),
        None => ("", reference),
    }
}

/// A folder's `.rbf` file names and when they were read.
struct Listing {
    mtime: SystemTime,
    at: SystemTime,
    names: Arc<[String]>,
}

/// The folders listed, by path.
static LISTINGS: Mutex<Option<HashMap<PathBuf, Listing>>> = Mutex::new(None);

/// The `.rbf` file names of `dir` (none when it cannot be read), kept
/// while its modification time is unchanged.
fn rbf_names(dir: &Path) -> Arc<[String]> {
    let Some(mtime) = std::fs::metadata(dir).and_then(|m| m.modified()).ok() else {
        return Arc::from(Vec::new());
    };
    {
        let cache = LISTINGS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(l) = cache.as_ref().and_then(|c| c.get(dir))
            && l.mtime == mtime
            && mtime.checked_add(FAT_TIME_STEP).is_some_and(|t| l.at >= t)
        {
            return l.names.clone();
        }
    }
    let at = SystemTime::now();
    let names: Arc<[String]> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| !e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| crate::core::utils::string_util::has_suffix_ignore_case(n, ".rbf"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into();
    log::debug!("MiSTer: {} core files in {}", names.len(), dir.display());
    LISTINGS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashMap::new)
        .insert(
            dir.to_path_buf(),
            Listing {
                mtime,
                at,
                names: names.clone(),
            },
        );
    names
}

/// The reference loading the newest file named exactly `reference`
/// (`dir/Name`, under `fat`), with its file name; `None` when there is
/// none.
fn pin(fat: &Path, reference: &str) -> Option<(String, String)> {
    let (dir, base) = split(reference);
    let names = rbf_names(&fat.join(dir));
    let file = names
        .iter()
        .filter(|n| cores::rbf_base_name(n).eq_ignore_ascii_case(base))
        .max()?
        .clone();
    let pinned = mgl::pinned_reference_in(reference, &names)?;
    Some((pinned, file))
}

/// [`pin`] of `reference` alone: the reference Main loads exactly the
/// newest file of that name with, or `None` when none is installed (the
/// launch keeps the system's reference then).
#[must_use]
pub fn pinned(fat: &Path, reference: &str) -> Option<String> {
    pin(fat, reference).map(|(r, _)| r)
}

/// The build date of the file Main loads for `reference`, `None` when it
/// is not installed or its name has no date.
#[must_use]
pub fn installed_build(fat: &Path, reference: &str) -> Option<u32> {
    let (dir, base) = split(reference);
    let names = rbf_names(&fat.join(dir));
    // Main's choice: the greatest name starting with the base
    names
        .iter()
        .filter(|n| {
            let n = n.as_bytes();
            n.len() > base.len()
                && n[..base.len()].eq_ignore_ascii_case(base.as_bytes())
                && matches!(n[base.len()], b'.' | b'_')
        })
        .max()
        .and_then(|n| build_date(n))
}

/// The cores the distribution renamed: the name now, the name before. A
/// card not updated since has the old one, and so may an `es_systems.cfg`
/// (the user's file, kept by the updates).
const RENAMED_CORES: &[(&str, &str)] = &[("MacPPC7300OC", "MacPPC7300_OC")];

/// The references of the core `rbf`: `rbf` itself, or for a renamed core
/// its current name then its former one, whichever `rbf` is.
#[must_use]
pub fn spellings(rbf: &str) -> Vec<String> {
    let (dir, base) = split(rbf);
    RENAMED_CORES
        .iter()
        .find(|(new, old)| base == *new || base == *old)
        .map_or_else(
            || vec![rbf.to_owned()],
            |(new, old)| vec![format!("{dir}/{new}"), format!("{dir}/{old}")],
        )
}

/// The candidates of variant `id` of the system's core `rbf`, in order.
fn candidates(id: &str, rbf: &str) -> Vec<String> {
    let (dir, base) = split(rbf);
    let (top, rest) = dir.split_once('/').unwrap_or((dir, ""));
    let rest = if rest.is_empty() {
        String::new()
    } else {
        format!("{rest}/")
    };
    match id {
        STANDARD => vec![rbf.to_owned()],
        RETROACHIEVEMENTS => vec![format!("{RA_CORES_DIR}/{base}")],
        UNSTABLE => vec![format!("{UNSTABLE_DIR}/{base}_unstable")],
        DUAL_SDRAM => vec![
            format!("{top} (Dual SDRAM)/{rest}{base}"),
            format!("{dir}/{base}_DualSDRAM"),
        ],
        DUAL_SDRAM_UNSTABLE => vec![format!("{UNSTABLE_DIR}/{base}_DualSDRAM_unstable")],
        YC => {
            let yc = format!("_YC{}", top.trim_start_matches('_'));
            vec![format!("{yc}/{base}YC2"), format!("{yc}/{base}YC")]
        }
        LLAPI => vec![format!("{LLAPI_DIR}/{base}_LLAPI")],
        _ => Vec::new(),
    }
}

/// The ids of the system core's variants, in the menus' order.
const IDS: [(&str, Kind); 7] = [
    (STANDARD, Kind::Standard),
    (RETROACHIEVEMENTS, Kind::RetroAchievements),
    (UNSTABLE, Kind::Unstable),
    (DUAL_SDRAM, Kind::DualSdram),
    (DUAL_SDRAM_UNSTABLE, Kind::DualSdramUnstable),
    (YC, Kind::Yc),
    (LLAPI, Kind::Llapi),
];

/// The installed variant `id` of the system's games (`None` when it is not
/// installed, or not a variant of this system).
#[must_use]
pub fn find(fat: &Path, spec: &MisterSpec, id: &str) -> Option<Variant> {
    if !applies_to(spec) {
        return None;
    }
    let rbf = spec.rbf.as_deref()?;
    if let Some(&(_, kind)) = IDS.iter().find(|(i, _)| *i == id) {
        return spellings(rbf)
            .iter()
            .flat_map(|rbf| candidates(id, rbf))
            .find_map(|c| {
                pin(fat, &c).map(|(rbf, file)| Variant {
                    id: id.to_owned(),
                    kind,
                    rbf,
                    build: build_date(&file),
                    core: None,
                })
            });
    }
    let index = spec.cores.iter().position(|c| c.rbf == id)?;
    let core = &spec.cores[index];
    let (rbf, file) = pin(fat, &core.rbf)?;
    let build = build_date(&file);
    // an older build cannot run these games: not offered
    if core
        .min_build
        .is_some_and(|min| build.is_some_and(|b| b < min))
    {
        return None;
    }
    Some(Variant {
        id: id.to_owned(),
        kind: Kind::Compatible,
        rbf,
        build,
        core: Some(index),
    })
}

/// Every installed variant of the system's games, in the menus' order
/// (the system core's, then its `<core>`s).
#[must_use]
pub fn installed(fat: &Path, spec: &MisterSpec) -> Vec<Variant> {
    if !applies_to(spec) {
        return Vec::new();
    }
    IDS.iter()
        .map(|(id, _)| (*id).to_owned())
        .chain(spec.cores.iter().map(|c| c.rbf.clone()))
        .filter_map(|id| find(fat, spec, &id))
        .collect()
}

/// The variant a launch uses: `choice` (an id, `""` or `auto` for AUTO)
/// with AUTO's order (see the module documentation). `Ok(None)`: AUTO
/// found nothing installed (the system's core is launched as written, and
/// the launcher reports it missing).
///
/// # Errors
///
/// [`MisterError::CoreNotFound`] when the chosen variant is not installed.
pub fn choose(
    fat: &Path,
    spec: &MisterSpec,
    choice: &str,
    retroachievements_first: bool,
) -> Result<Option<Variant>> {
    let choice = choice.trim();
    if !choice.is_empty() && choice != "auto" {
        return find(fat, spec, choice).map(Some).ok_or_else(|| {
            MisterError::CoreNotFound(format!(
                "{choice} build of {}",
                spec.rbf.as_deref().unwrap_or("")
            ))
        });
    }
    let order = if retroachievements_first {
        [RETROACHIEVEMENTS, STANDARD]
    } else {
        [STANDARD, RETROACHIEVEMENTS]
    };
    Ok(order
        .iter()
        .map(|id| (*id).to_owned())
        .chain(spec.cores.iter().map(|c| c.rbf.clone()))
        .find_map(|id| find(fat, spec, &id)))
}

/// The set name of a RetroAchievements launch of a game whose MGL had
/// `setname` (`None`: the core's own name, the base of `rbf`).
#[must_use]
pub fn ra_setname(setname: Option<&str>, rbf: &str) -> String {
    let name = setname.unwrap_or_else(|| split(rbf).1);
    format!("{RA_SETNAME_PREFIX}{name}")
}

#[cfg(test)]
mod tests;
