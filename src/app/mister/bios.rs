//! `mister::bios`: not an ES file (MiSTer platform layer).
//!
//! The BIOS and boot ROM files the cores cannot start without: MISSING
//! BIOS CHECK (GAME SETTINGS) and the warning before a launch, which
//! Batocera gets from its `batocera-systems` script. See
//! `docs/porting/mister-bios.md`.
//!
//! [`NEEDS`] only has what is certain: a file a core has a replacement for,
//! or one only some games need without their name telling, is not in it. A
//! system that is not in it is never warned about.
//!
//! The files are looked for where Main_MiSTer looks for them: the core's
//! home folder ([`home_dir`], Main's `findPrefixDir`), and next to the game
//! for the CD cores. A file is there or not: its content is not checked
//! (the cores take several versions, and some files are put together by
//! hand).
//!
//! Cost: nothing until asked; before a launch, a dozen `stat`s for a system
//! of the table, none for the others.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::game_drives::{Layout, main_root_usb};
use super::mgl::Mgl;
use super::spec::MisterSpec;

/// One file a system needs: the system, the core's home folder, the files
/// that will do (any of them), and the extensions it is needed for (all
/// when empty).
///
/// A file is in the home folder, or: `@game/`, the game's folder;
/// `@parent/`, the folder above; `@config/`, Main's settings (a file chosen
/// in the core's menu is remembered there); `@root/`, the storage's root;
/// `@legacy`, `<core>.rom` where Main looks for it last.
type Need = (&'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
const NEEDS: &[Need] = &[
    ("fds", "NES", "boot.rom|boot0.rom|@legacy", ""),
    ("nes", "NES", "boot.rom|boot0.rom|@legacy", ".fds"),
    ("snes", "SNES", "bsx_bios.rom|@game/bsx_bios.rom", ".bs"),
    ("n64", "N64", "boot.rom|boot0.rom|@legacy|boot1.rom", ""),
    ("segacd", "MegaCD", "boot.rom|@parent/cd_bios.rom", ""),
    ("saturn", "Saturn", "boot.rom|@game/cd_bios.rom|@parent/cd_bios.rom", ""),
    ("3do", "3DO", "boot.rom|@game/cd_bios.rom|@parent/cd_bios.rom", ""),
    ("psx", "PSX", "boot.rom|boot0.rom|@legacy|boot1.rom|boot2.rom|boot3.rom|@game/cd_bios.rom|@parent/cd_bios.rom", ""),
    ("pcenginecd", "TGFX16-CD", "cd_bios.rom|@game/cd_bios.rom", ""),
    ("pcfx", "PCFX", "boot.rom|boot0.rom|@legacy", ""),
    ("neogeo", "NEOGEO", "uni-bios.rom|neo-epo.sp1", ""),
    ("neogeomvs", "NEOGEO", "uni-bios.rom|sp-s2.sp1", ""),
    ("neogeocd", "NeoGeo-CD", "uni-bioscd.rom|top-sp1.bin|neocd.bin", ""),
    ("ngpc", "NGPC", "boot.rom|boot0.rom|@legacy", ""),
    ("ngp", "NGPC", "boot.rom|boot0.rom|@legacy|boot1.rom", ""),
    ("atarilynx", "AtariLynx", "boot.rom|boot0.rom|@legacy", ""),
    ("atarijaguar", "Jaguar", "boot.rom|boot0.rom|@legacy|@config/Jaguar.f2", ""),
    ("atarijaguarcd", "Jaguar", "boot.rom|boot0.rom|@legacy|@config/Jaguar.f2", ""),
    ("atarijaguarcd", "Jaguar", "boot1.rom|@config/Jaguar.f3", ""),
    ("intellivision", "Intellivision", "boot.rom|boot0.rom|@legacy", ""),
    ("intellivision", "Intellivision", "boot1.rom|boot.rom", ""),
    ("astrocade", "Astrocade", "boot.rom|boot0.rom|@legacy", ""),
    ("cdimono1", "CD-i", "boot.rom|boot0.rom|@legacy", ""),
    ("cdimono1", "CD-i", "boot1.rom", ""),
    ("creativision", "CreatiVision", "boot.rom|boot0.rom|@legacy|@config/CreatiVision.f2", ""),
    ("gamate", "Gamate", "boot.rom|boot0.rom|@legacy", ""),
    ("gamecom", "GameCom", "boot.rom|boot0.rom|@legacy", ""),
    ("gameking", "GameKing", "boot.rom|boot0.rom|@legacy", ""),
    ("scv", "SCV", "boot.rom|boot0.rom|@legacy", ""),
    ("supracan", "SuperAcan", "boot.rom|boot0.rom|@legacy", ""),
    ("supracan", "SuperAcan", "boot1.rom|boot.rom", ""),
    ("supracan", "SuperAcan", "boot2.rom|boot.rom", ""),
    ("loopy", "Loopy", "boot.rom|boot0.rom|@legacy", ""),
    ("wonderswan", "WonderSwan", "boot.rom|boot0.rom|@legacy|boot1.rom", ".ws"),
    ("wonderswan", "WonderSwanColor", "boot1.rom", ".wsc"),
    ("wonderswan", "PocketChallengeV2", "boot.rom|boot0.rom|@legacy|boot1.rom", ".pc2"),
    ("wonderswancolor", "WonderSwanColor", "boot1.rom", ""),
    ("pocketchallengev2", "PocketChallengeV2", "boot.rom|boot0.rom|@legacy|boot1.rom", ""),
    ("pippin", "Pippin", "boot.rom|boot0.rom|@legacy", ""),
    ("fmtowns", "Marty", "mrom.m36", ""),
    ("fmtowns", "Marty", "mrom.m37", ""),
    ("ngage", "NGage", "boot.rom|boot0.rom|@legacy", ""),
    ("ngage", "NGage", "boot1.rom", ""),
    ("pv2000", "Casio_PV-2000", "boot.rom|boot0.rom|@legacy", ""),
    ("pc88", "PC8801", "boot.rom|boot0.rom|@legacy|@config/PC8801.f0", ""),
    ("coco3", "COCO3", "boot.rom|boot0.rom|@legacy", ""),
    ("coco", "CoCo2", "boot.rom|boot0.rom|@legacy|boot1.rom|boot2.rom", ""),
    ("coco", "CoCo2", "boot3.rom", ".dsk"),
    ("trs-80", "TRS-80", "boot.rom|boot0.rom|@legacy", ""),
    ("moto", "TOMO", "boot.rom|boot0.rom|@legacy|@config/TOMO.f0", ""),
    ("sv328", "SVI328", "boot.rom|boot0.rom|@legacy", ".cas"),
    ("3b1", "3B1", "boot.rom|boot0.rom|@legacy", ""),
    ("3b1", "3B1", "boot1.rom", ""),
    ("bml3", "BasicMasterL3", "boot.rom|boot0.rom|@legacy", ""),
    ("alphastation", "DECAlphaStation200", "boot.rom|boot0.rom|@legacy", ""),
    ("alphastation", "DECAlphaStation200", "boot1.rom", ""),
    ("exl100", "EXL100", "boot.rom|boot0.rom|@legacy", ""),
    ("hp9k385", "HP9K385", "boot.rom|boot0.rom|@legacy", ""),
    ("hp9k715", "HP9K715", "boot.rom|boot0.rom|@legacy", ""),
    ("rs6000", "IBMRS6K7248", "boot.rom|boot0.rom|@legacy", ""),
    ("interact", "Interact", "boot.rom|boot0.rom|@legacy", ""),
    ("jr100", "JR100", "boot.rom|boot0.rom|@legacy", ""),
    ("laser500", "LASER500", "boot.rom|boot0.rom|@legacy", ""),
    ("mtx", "MTX512", "boot.rom|boot0.rom|@legacy", ""),
    ("maclc", "MacLC", "boot.rom|boot0.rom|@legacy", ""),
    ("macse30", "MACSE30", "boot.rom|boot0.rom|@legacy", ""),
    ("maciici", "MACIICI", "boot.rom|boot0.rom|@legacy", ""),
    ("maciicx", "MACIICX", "boot.rom|boot0.rom|@legacy", ""),
    ("macquadra", "MacQuadra800", "boot.rom|boot0.rom|@legacy", ""),
    ("macppc", "MacPPC7300", "boot.rom|boot0.rom|@legacy", ""),
    ("macintosh", "MACPLUS", "boot.rom|boot0.rom|@legacy|boot1.rom|boot2.rom|boot3.rom", ""),
    ("next", "NeXT", "boot.rom|boot0.rom|@legacy|boot1.rom", ""),
    ("nextcolor", "NeXT-Color", "boot.rom|boot0.rom|@legacy", ""),
    ("osborne", "Osborne", "boot.rom|boot0.rom|@legacy", ""),
    ("osborne", "Osborne", "boot1.rom", ""),
    ("p2000t", "P2000T", "boot.rom|boot0.rom|@legacy", ""),
    ("pc6001", "PC6001", "boot.rom|boot0.rom|@legacy", ""),
    ("pc8001", "PC8001", "boot.rom|boot0.rom|@legacy", ""),
    ("pasopia7", "Pasopia7", "boot.rom|boot0.rom|@legacy", ""),
    ("ql", "QL", "boot.rom|boot0.rom|@legacy", ""),
    ("sc3000", "SC3000", "boot.rom|boot0.rom|@legacy", ".sf7"),
    ("sgiindy", "SGIIndy", "boot.rom|boot0.rom|@legacy", ""),
    ("mz2500", "SharpMZ2500", "boot.rom|boot0.rom|@legacy", ""),
    ("x1", "SharpX1", "boot.rom|boot0.rom|@legacy", ""),
    ("x1", "SharpX1", "boot1.rom", ".tap"),
    ("smc777", "SonySMC777", "boot.rom|boot0.rom|@legacy", ""),
    ("sun2", "Sun-2", "boot.rom|boot0.rom|@legacy", ""),
    ("sun3", "Sun-3", "boot.rom|boot0.rom|@legacy", ""),
    ("sparcstation", "SunSparcStation", "boot.rom|boot0.rom|@legacy", ""),
    ("tsconf", "TSConf", "boot.rom|boot0.rom|@legacy", ""),
    ("vg5000", "VG5000", "boot.rom|boot0.rom|@legacy", ""),
    ("videobrain", "VideoBrain", "boot.rom|boot0.rom|@legacy", ""),
    ("tutor", "TomyTutor", "boot.rom|boot0.rom|@legacy|@config/TomyTutor.f1", ""),
    ("apple2gs", "Apple-IIgs", "boot.rom|boot0.rom|@legacy|boot1.rom", ""),
    ("x68000", "X68000", "boot.rom|boot0.rom|@legacy", ""),
    ("zxspectrum", "Spectrum", "boot.rom|boot0.rom|@legacy", ""),
    ("amstradcpc", "Amstrad", "boot.rom|@legacy|@config/Amstrad.f0", ""),
    ("c128", "C128", "boot.rom|boot0.rom|@legacy|@config/C128.f3", ""),
    ("c128", "C128", "boot1.rom|@config/C128.f4", ".d64 .g64 .d71 .g71 .d81"),
    ("cbm2", "CBM-II", "boot.rom|boot0.rom|@legacy|boot1.rom|boot2.rom", ""),
    ("pc", "AO486", "boot0.rom", ""),
    ("pc", "AO486", "boot1.rom", ""),
    ("atarist", "AtariST", "TOS.IMG|@config/ATARIST0.CFG", ""),
    ("amiga", "Amiga", "KICK.ROM|@root/KICK.ROM|@config/Minimig.cfg", ""),
    ("amigacd32", "Amiga", "KICK.ROM|@root/KICK.ROM|@config/Minimig.cfg|CD32.rom", ""),
    ("atari800", "ATARI800", "boot.rom|boot0.rom|@legacy|boot2.rom|@config/ATARI800.f4|@config/ATARI800.f5|@config/ATARI800.f6", ""),
];

/// A file that is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// Where it is expected, with the names that will do
    /// (`/media/fat/games/PSX/boot.rom / boot0.rom`).
    pub path: String,
    /// The extensions it is needed for; empty for all.
    pub extensions: &'static str,
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.path)?;
        if self.extensions.is_empty() {
            Ok(())
        } else {
            write!(f, " ({})", self.extensions)
        }
    }
}

/// What is checked of a system.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub system: String,
    /// The core (`_Console/PSX`).
    pub rbf: String,
    /// The core's home folder when a launch gives it another one than the
    /// table's.
    pub home: Option<String>,
    /// The same for the kinds of files launched under a set name of their
    /// own (`.fds` of the NES).
    pub homes: BTreeMap<String, String>,
    /// The extensions of the games, lowercase; `None` for any.
    pub extensions: Option<BTreeSet<String>>,
    /// The games' folders, for the files next to them.
    pub game_dirs: BTreeSet<PathBuf>,
}

fn needs(system: &str) -> impl Iterator<Item = &'static Need> {
    NEEDS.iter().filter(move |n| n.0 == system)
}

/// Whether the table has `system`.
#[must_use]
pub fn knows(system: &str) -> bool {
    needs(system).next().is_some()
}

/// The systems of the table, once each.
#[must_use]
pub fn systems() -> Vec<&'static str> {
    let mut all: Vec<&str> = NEEDS.iter().map(|n| n.0).collect();
    all.dedup();
    all
}

/// `.ext` of `path`, lowercase.
fn extension(path: &Path) -> String {
    path.extension().map_or_else(String::new, |e| {
        format!(".{}", e.to_string_lossy().to_lowercase())
    })
}

/// The home folder a set name gives: Main takes the set name unless
/// `same_dir` keeps the core's.
fn renamed(setname: Option<&str>, same_dir: bool) -> Option<String> {
    setname.filter(|_| !same_dir).map(str::to_owned)
}

impl Query {
    /// What launching `rom` needs, from the launch's own MGL; `None` when
    /// nothing is known: another core than the system's was chosen, whose
    /// files may differ.
    pub fn launch(spec: &MisterSpec, mgl: &Mgl, rom: &Path) -> Option<Self> {
        let base = |rbf: &str| rbf.rsplit('/').next().unwrap_or("").to_lowercase();
        let own = base(spec.rbf.as_deref()?);
        let used = base(&mgl.rbf);
        let another = spec
            .cores
            .iter()
            .any(|c| used.starts_with(&base(&c.rbf)) && !own.starts_with(&base(&c.rbf)));
        if !used.starts_with(&own) || another {
            return None;
        }
        let home = renamed(mgl.setname.as_deref(), mgl.setname_same_dir);
        let extension = extension(rom);
        Some(Self {
            system: spec.system.clone(),
            rbf: mgl.rbf.clone(),
            homes: home
                .iter()
                .map(|h| (extension.clone(), h.clone()))
                .collect(),
            home,
            extensions: Some(BTreeSet::from([extension])),
            game_dirs: rom.parent().map(Path::to_path_buf).into_iter().collect(),
        })
    }

    /// What the games `roms` of a system need.
    pub fn library<'a>(spec: &MisterSpec, roms: impl Iterator<Item = &'a Path>) -> Self {
        let beside =
            needs(&spec.system).any(|n| n.2.contains("@game/") || n.2.contains("@parent/"));
        let mut extensions = BTreeSet::new();
        let mut game_dirs = BTreeSet::new();
        for rom in roms {
            extensions.insert(extension(rom));
            if beside && let Some(dir) = rom.parent() {
                game_dirs.insert(dir.to_path_buf());
            }
        }
        let homes = extensions
            .iter()
            .filter_map(|e: &String| {
                let slot = spec.select_slot(Path::new(&format!("x{e}")))?;
                let name = slot.setname.as_deref().or(spec.setname.as_deref());
                let home = renamed(name, slot.same_dir.unwrap_or(spec.same_dir))?;
                Some((e.clone(), home))
            })
            .collect();
        Self {
            homes,
            system: spec.system.clone(),
            rbf: spec.rbf.clone().unwrap_or_default(),
            home: renamed(spec.setname.as_deref(), spec.same_dir),
            extensions: Some(extensions),
            game_dirs,
        }
    }
}

/// Main's `findPrefixDir`: the first folder named `name` on the USB drives,
/// the network, the CIFS share, then the card, directly or in `games`; the
/// place it would have on the card when there is none.
fn home_dir(layout: &Layout, name: &str) -> PathBuf {
    let usb = (0..6).map(|n| layout.media.join(format!("usb{n}")));
    let others = [
        layout.media.join("network"),
        layout.fat.join("cifs"),
        layout.fat.clone(),
    ];
    usb.chain(others)
        .flat_map(|root| [root.join(name), root.join("games").join(name)])
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| layout.fat.join("games").join(name))
}

/// Main's last resort, `<core>.ROM`: next to the core, at the root and in
/// `bootrom`.
fn has_legacy(root: &Path, home: &str, rbf: &str) -> bool {
    let (dir, core) = rbf.rsplit_once('/').unwrap_or(("", rbf));
    [home, core].iter().any(|name| {
        ["rom", "ROM"].iter().any(|ext| {
            let file = format!("{name}.{ext}");
            [dir, "", "bootrom"]
                .iter()
                .any(|d| root.join(d).join(&file).is_file())
        })
    })
}

/// The files `query`'s system misses.
pub fn missing(layout: &Layout, query: &Query) -> Vec<Missing> {
    let mut out = Vec::new();
    // Main's settings and cores are on its own storage
    let root = main_root_usb(layout, &layout.read_mounts())
        .map_or_else(|| layout.fat.clone(), |usb| layout.map(&usb));
    for (_, home, files, extensions) in needs(&query.system) {
        let wanted = query.extensions.as_ref().is_none_or(|have| {
            extensions.is_empty() || extensions.split(' ').any(|e| have.contains(e))
        });
        if !wanted {
            continue;
        }
        let renamed = if extensions.is_empty() {
            query.home.as_ref()
        } else {
            extensions.split(' ').find_map(|e| query.homes.get(e))
        };
        let home = renamed.map_or(*home, String::as_str);
        let dir = home_dir(layout, home);
        let found = files.split('|').any(|file| {
            if file == "@legacy" {
                has_legacy(&root, home, &query.rbf)
            } else if let Some(f) = file.strip_prefix("@config/") {
                root.join("config").join(f).is_file()
            } else if let Some(f) = file.strip_prefix("@root/") {
                root.join(f).is_file()
            } else if let Some(f) = file.strip_prefix("@game/") {
                query.game_dirs.iter().any(|d| d.join(f).is_file())
            } else if let Some(f) = file.strip_prefix("@parent/") {
                query
                    .game_dirs
                    .iter()
                    .filter_map(|d| d.parent())
                    .any(|d| d.join(f).is_file())
            } else {
                dir.join(file).is_file()
            }
        });
        if !found {
            let names: Vec<&str> = files
                .split('|')
                .filter(|f| !f.starts_with('@'))
                .take(2)
                .collect();
            out.push(Missing {
                path: format!("{}/{}", dir.display(), names.join(" / ")),
                extensions,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
