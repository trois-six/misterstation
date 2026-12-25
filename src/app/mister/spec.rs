//! `mister::spec`: not an ES file (platform layer).
//!
//! The optional `<mister>` child of a `<system>` in `es_systems.cfg` says
//! which MiSTer core runs the system's games and how each file is handed to
//! it. EmulationStation ignores unknown elements, so a file carrying
//! `<mister>` stays valid for ES (which keeps using `<command>`).
//!
//! ```xml
//! <system>
//!   <name>nes</name>
//!   ...
//!   <command>mister</command>
//!   <mister rbf="_Console/NES" folder="NES">
//!     <slot ext=".nes" type="f" index="0" delay="2"/>
//!     <slot ext=".fds" type="f" index="0" delay="2" setname="FDS"/>
//!   </mister>
//! </system>
//! ```
//!
//! Attributes of `<mister>`:
//! * `rbf`: core reference for `<rbf>`, relative to `/media/fat`, without
//!   date or extension (`_Console/NES`). Required unless `mode="direct"`.
//! * `mode`: `mgl` (default) writes an MGL; `direct` sends the game file
//!   itself to `load_core` (arcade `.mra`, `.mgl`, `.rbf`). Files ending in
//!   `.mra`, `.mgl` or `.rbf` are always launched directly.
//! * `setname`, `same_dir="1"`: `<setname>` of the MGL.
//! * `folder`: games folder name(s) (comma separated): in MiSTer mode the
//!   system also shows the games of these folders on the merged USB drives
//!   and network shares, as Main_MiSTer names them
//!   (`/media/usbN/games/<folder>`, ...; see `mister::game_drives`).
//! * `browse="main"`: the system's folder is listed as Main_MiSTer's Cores
//!   menu lists it (only `_` folders, no menu core, Main's names), see
//!   [`super::core_browser`] and [`MainBrowse`]; its gamelist is kept in
//!   the home folder, never written into Main's folders. Its `folder`
//!   names other top `_` folders of Main's root it lists too
//!   (`core_browser::browse_roots`), never the drives' folders.
//! * `type`, `index`, `delay`, `reset_delay`, `reset_hold`: a default slot,
//!   used for any extension no `<slot>` claims. Shorthand for one-slot
//!   systems: `<mister rbf="_Console/SNES" type="f" index="1" delay="2"/>`.
//!
//! `<slot>` children: `ext` (extensions, whitespace or comma separated,
//! case-insensitive, `?` matches one character), `type` (`f`/`s`), `index`,
//! `delay` (seconds, default 1), optional `reset_delay`/`reset_hold` (adds
//! `<reset>`), and optional `rbf`/`setname`/`same_dir` overrides. A slot
//! with its own `rbf` always loads that core: the core chosen for the
//! system or the game (`<emulators>`, a core variant) applies to the other
//! slots only (Degauss's rule for the MSX1 tapes and hard disks, which
//! only the unified MSX core loads). `minbuild="YYYYMMDD"`: the core's
//! installed build must be that one or newer (an older build cannot load
//! these files: the launch fails before Main is asked).
//! `romsets="1"`: the slot also loads the core's ROM sets, a zip or a
//! folder its `romsets.xml` names (the Neo Geo core, see
//! [`super::romsets`]); such a set is listed as a game and launched
//! through this slot.
//!
//! A type and index that no entry of the core's menu has, but that earlier
//! catalogues used, are read as the right ones ([`CORRECTED_SLOTS`]).
//!
//! `<option name value [page] [default="1"]>` children become MGL options.
//!
//! `<core rbf label [setname same_dir] [minbuild]>` children: another core
//! that runs the system's games (Degauss's compatible cores: the unified
//! MSX core for the MSX1 games, the Neo Geo Turbo builds), offered with
//! the installed core variants ([`super::core_variants`]); its own
//! `<slot>` children replace the system's (the slots of that core's menu),
//! none keeps them; an older build than `minbuild` is not offered.

use std::path::{Path, PathBuf};

use crate::core::utils::pugixml::XmlNode;

use super::mgl::{FileItem, Item, LoadType, Mgl, MglOption, PathStyle, ResetItem};
use super::{MisterError, Result};

/// How games of a system are launched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchMode {
    /// Write an MGL and load it.
    #[default]
    Mgl,
    /// `load_core` the game file itself.
    Direct,
}

/// How one kind of file is loaded into the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// Lowercase extensions with their dot (`.nes`, `.e??`); empty means
    /// "any extension" (the default slot).
    pub extensions: Vec<String>,
    pub load_type: LoadType,
    pub index: u32,
    pub delay: u32,
    pub reset: Option<ResetItem>,
    pub rbf: Option<String>,
    pub setname: Option<String>,
    pub same_dir: Option<bool>,
    /// `romsets="1"`: loads the ROM sets of the core's `romsets.xml` too.
    pub romsets: bool,
    /// `minbuild`: the oldest build of the core that loads these files
    /// (`YYYYMMDD`).
    pub min_build: Option<u32>,
}

/// A `<core>` child: another core running the system's games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatCore {
    /// Its `<rbf>` reference (`_Computer/MSX`).
    pub rbf: String,
    /// Its name in the menus.
    pub label: String,
    pub setname: Option<String>,
    pub same_dir: bool,
    /// The oldest build that runs the system's games (`YYYYMMDD`): an
    /// older one is not offered.
    pub min_build: Option<u32>,
    /// Its own slots; empty: the system's.
    pub slots: Vec<Slot>,
}

/// The `<mister>` element of a system.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MisterSpec {
    /// `<name>` of the system (for messages).
    pub system: String,
    pub mode: LaunchMode,
    pub rbf: Option<String>,
    pub setname: Option<String>,
    pub same_dir: bool,
    pub folders: Vec<String>,
    /// `alias`: other names of the system's `<path>` folder, listed beside
    /// it when they exist, on the SD card too (`folder=` names the folders
    /// of the merged storages only).
    pub aliases: Vec<String>,
    /// `<slot>`s, in document order.
    pub slots: Vec<Slot>,
    /// Slot built from the attributes of `<mister>` itself.
    pub default_slot: Option<Slot>,
    pub options: Vec<MglOption>,
    /// `browse="main"`: listed as Main's Cores menu lists its folders.
    pub browse: Option<MainBrowse>,
    /// `<core>` children, in document order.
    pub cores: Vec<CompatCore>,
}

/// How a `browse="main"` system is listed ([`super::core_browser`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MainBrowse {
    /// The top `_` folders other systems list, left out (filled when the
    /// systems load, `core_browser::folders_listed_elsewhere`).
    pub skip: Vec<String>,
}

impl MainBrowse {
    /// Whether the top folder `name` is another system's.
    #[must_use]
    pub fn skips(&self, name: &str) -> bool {
        self.skip.iter().any(|s| s.eq_ignore_ascii_case(name))
    }
}

/// What [`MisterSpec::plan_on`] decided for one game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchPlan {
    /// Write this MGL, then `load_core` it.
    Mgl(Mgl),
    /// `load_core` this file directly.
    Direct(PathBuf),
}

pub(crate) const DIRECT_EXTENSIONS: [&str; 3] = [".mra", ".mgl", ".rbf"];

impl MisterSpec {
    /// Reads the `<mister>` child of a `<system>` node; `Ok(None)` when the
    /// system has none.
    pub fn from_system_node(system: XmlNode<'_>) -> Result<Option<Self>> {
        let Some(m) = system.child("mister") else {
            return Ok(None);
        };
        let name = system.child("name").map_or("", |n| n.text().get()).trim();
        Self::from_node(m, name).map(Some)
    }

    /// Reads a `<mister>` element.
    pub fn from_node(node: XmlNode<'_>, system: &str) -> Result<Self> {
        let err = |why: String| MisterError::InvalidSpec(format!("system \"{system}\": {why}"));
        let mode = match attr(node, "mode").map(str::trim) {
            None | Some("") | Some("mgl") => LaunchMode::Mgl,
            Some("direct") => LaunchMode::Direct,
            Some(other) => return Err(err(format!("unknown mode \"{other}\""))),
        };
        let browse = match attr(node, "browse").map(str::trim) {
            None | Some("") => None,
            Some("main") => Some(MainBrowse::default()),
            Some(other) => return Err(err(format!("unknown browse \"{other}\""))),
        };
        let rbf = non_empty(attr(node, "rbf"));
        if mode == LaunchMode::Mgl && rbf.is_none() {
            return Err(err("rbf is required unless mode=\"direct\"".to_string()));
        }
        let names = |attribute: &str| -> Vec<String> {
            attr(node, attribute)
                .unwrap_or("")
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        };
        let folders = names("folder");
        let aliases = names("alias");

        let default_slot = if attr(node, "type").is_some() {
            Some(parse_slot(node, false).map_err(err)?)
        } else {
            None
        };
        let mut slots = Vec::new();
        let mut options = Vec::new();
        let mut cores = Vec::new();
        for child in node.children().filter(|n| n.is_element()) {
            match child.name() {
                "slot" => slots.push(parse_slot(child, true).map_err(err)?),
                "core" => cores.push(parse_core(child).map_err(err)?),
                "option" => {
                    let name = attr(child, "name").unwrap_or("").to_string();
                    let value = attr(child, "value").unwrap_or("").to_string();
                    if name.is_empty() || value.is_empty() {
                        return Err(err("<option> needs name and value".to_string()));
                    }
                    options.push(MglOption {
                        name,
                        value,
                        page: non_empty(attr(child, "page")),
                        default: attr(child, "default") == Some("1"),
                    });
                }
                other => log::warn!("system \"{system}\": unknown <mister> child <{other}>"),
            }
        }
        let mut default_slot = default_slot;
        if let Some(rbf) = attr(node, "rbf") {
            for slot in slots.iter_mut().chain(&mut default_slot) {
                correct_slot(rbf, slot);
            }
        }
        if mode == LaunchMode::Mgl && slots.is_empty() && default_slot.is_none() {
            return Err(err("no <slot> and no type/index on <mister>".to_string()));
        }
        Ok(Self {
            system: system.to_string(),
            mode,
            rbf,
            setname: non_empty(attr(node, "setname")),
            same_dir: attr(node, "same_dir") == Some("1"),
            folders,
            aliases,
            slots,
            default_slot,
            options,
            browse,
            cores,
        })
    }

    /// The slot for `path`: the `<slot>` with the longest matching
    /// extension, else the default slot.
    pub fn select_slot(&self, path: &Path) -> Option<&Slot> {
        select_in(&self.slots, path)
            .or(self.default_slot.as_ref())
            // a ROM set (a zip or a folder): the slot loading them
            .or_else(|| self.romset_slot())
    }

    /// The `<slot>` loading the core's ROM sets (`romsets="1"`), if any.
    #[must_use]
    pub fn romset_slot(&self) -> Option<&Slot> {
        self.slots.iter().find(|s| s.romsets)
    }

    /// Whether the system's core loads ROM sets that its `romsets.xml`
    /// names (zips and folders listed as games, see [`super::romsets`]).
    #[must_use]
    pub fn lists_romsets(&self) -> bool {
        self.romset_slot().is_some()
    }

    /// Whether `name` (a file name or a path) has an extension listed by a
    /// `<slot>` (the default slot, which takes any extension, does not
    /// count).
    #[must_use]
    pub fn has_slot_for(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        self.slots
            .iter()
            .any(|s| s.extensions.iter().any(|e| ext_matches(&name, e)))
    }

    /// Whether `name` ends with one of `extensions` that a mounting
    /// (`type="s"`) `<slot>` lists: a disc image the core reads with
    /// random access (see `mister::unpack`).
    #[must_use]
    pub fn mounts(&self, name: &str, extensions: &[&str]) -> bool {
        let name = name.to_ascii_lowercase();
        self.slots.iter().any(|s| {
            s.load_type == LoadType::Mount
                && s.extensions
                    .iter()
                    .any(|e| extensions.contains(&e.as_str()) && ext_matches(&name, e))
        })
    }

    /// Whether a mounting `<slot>` lists one of `extensions` (the system's
    /// core reads disc images).
    #[must_use]
    pub fn mounts_any(&self, extensions: &[&str]) -> bool {
        self.slots.iter().any(|s| {
            s.load_type == LoadType::Mount
                && s.extensions
                    .iter()
                    .any(|e| extensions.contains(&e.as_str()))
        })
    }

    /// Decides how to launch `rom` (an absolute path), on the system's own
    /// core (the launcher calls [`Self::plan_on`] with the core chosen).
    #[cfg(test)]
    pub fn plan(&self, rom: &Path, style: PathStyle) -> Result<LaunchPlan> {
        self.plan_on(rom, style, None)
    }

    /// Whether the slot loading `rom` names its own core (`rbf`): no core
    /// choice applies to it.
    #[must_use]
    pub fn slot_has_own_core(&self, rom: &Path) -> bool {
        self.select_slot(rom).is_some_and(|s| s.rbf.is_some())
    }

    /// The oldest build of the core loading `rom` (its slot's `minbuild`,
    /// on `core` that core's own slot's, else the core's), if any.
    #[must_use]
    pub fn min_build(&self, rom: &Path, core: Option<&CompatCore>) -> Option<u32> {
        let slot = self.select_slot(rom)?;
        match core {
            Some(core) if slot.rbf.is_none() => select_in(&core.slots, rom)
                .and_then(|s| s.min_build)
                .or(core.min_build),
            _ => slot.min_build,
        }
    }

    /// How to launch `rom` (an absolute path), on the compatible core
    /// `core` (one of [`Self::cores`]) when given: its rbf, its set name
    /// when it has one, and its own slots when it has some (a file none of
    /// them loads has no slot); a slot of the system naming its own core
    /// keeps it.
    ///
    /// # Errors
    ///
    /// [`MisterError::NoSlot`] when no slot loads `rom`,
    /// [`MisterError::InvalidSpec`] without an rbf and
    /// [`MisterError::InvalidMgl`] for a path that is not UTF-8.
    pub fn plan_on(
        &self,
        rom: &Path,
        style: PathStyle,
        core: Option<&CompatCore>,
    ) -> Result<LaunchPlan> {
        let lower = rom
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if self.mode == LaunchMode::Direct || DIRECT_EXTENSIONS.iter().any(|e| lower.ends_with(e)) {
            return Ok(LaunchPlan::Direct(rom.to_path_buf()));
        }
        let no_slot = || MisterError::NoSlot {
            system: self.system.clone(),
            path: rom.to_path_buf(),
        };
        let mut slot = self.select_slot(rom).ok_or_else(no_slot)?;
        let mut setname = slot.setname.clone().or_else(|| self.setname.clone());
        let mut same_dir = slot.same_dir.unwrap_or(self.same_dir);
        let rbf = match (&slot.rbf, core) {
            (Some(own), _) => own.clone(),
            (None, Some(core)) => {
                if !core.slots.is_empty() {
                    slot = select_in(&core.slots, rom).ok_or_else(no_slot)?;
                }
                if core.setname.is_some() {
                    setname.clone_from(&core.setname);
                    same_dir = core.same_dir;
                }
                core.rbf.clone()
            }
            (None, None) => self.rbf.clone().ok_or_else(|| {
                MisterError::InvalidSpec(format!("system \"{}\": no rbf", self.system))
            })?,
        };
        let path = rom
            .to_str()
            .ok_or_else(|| MisterError::InvalidMgl(format!("non UTF-8 path {}", rom.display())))?;
        // the drive the image is made for, where the extension is shared
        let index = match slot.load_type {
            LoadType::Mount => super::disk_layout::drive_for(&rbf, rom, slot.index),
            LoadType::File => slot.index,
        };
        let mut items = vec![Item::File(FileItem {
            delay: slot.delay,
            load_type: slot.load_type,
            index,
            path: path.to_string(),
        })];
        if let Some(r) = slot.reset {
            items.push(Item::Reset(r));
        }
        Ok(LaunchPlan::Mgl(Mgl {
            rbf,
            setname,
            setname_same_dir: same_dir,
            items,
            options: self.options.clone(),
            path_style: style,
        }))
    }
}

/// The slot of `slots` for `path`: the longest matching extension, the
/// first in document order winning ties.
fn select_in<'a>(slots: &'a [Slot], path: &Path) -> Option<&'a Slot> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    slots
        .iter()
        .filter_map(|s| {
            s.extensions
                .iter()
                .filter(|e| ext_matches(&name, e))
                .map(|e| e.len())
                .max()
                .map(|len| (len, s))
        })
        .fold(None::<(usize, &Slot)>, |best, (len, s)| match best {
            Some((b, _)) if b >= len => best,
            _ => Some((len, s)),
        })
        .map(|(_, s)| s)
}

/// A `minbuild` attribute (`YYYYMMDD`).
fn parse_build(node: XmlNode<'_>) -> std::result::Result<Option<u32>, String> {
    match attr(node, "minbuild").map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) if v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()) => Ok(v.parse().ok()),
        Some(v) => Err(format!("minbuild=\"{v}\" is not a YYYYMMDD date")),
    }
}

/// A `<core>` child.
fn parse_core(node: XmlNode<'_>) -> std::result::Result<CompatCore, String> {
    let rbf = non_empty(attr(node, "rbf")).ok_or("<core> without rbf")?;
    let label = non_empty(attr(node, "label")).ok_or("<core> without label")?;
    let mut slots = Vec::new();
    for child in node.children().filter(|n| n.is_element()) {
        match child.name() {
            "slot" => {
                let slot = parse_slot(child, true)?;
                if slot.rbf.is_some() || slot.romsets {
                    return Err("a <slot> of <core> takes no rbf or romsets".to_string());
                }
                slots.push(slot);
            }
            other => return Err(format!("unknown <core> child <{other}>")),
        }
    }
    Ok(CompatCore {
        rbf,
        label,
        setname: non_empty(attr(node, "setname")),
        same_dir: attr(node, "same_dir") == Some("1"),
        min_build: parse_build(node)?,
        slots,
    })
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The value of an attribute, if present.
fn attr<'a>(node: XmlNode<'a>, name: &str) -> Option<&'a str> {
    node.attribute(name).map(|a| a.value())
}

fn parse_u32(
    node: XmlNode<'_>,
    name: &str,
    default: Option<u32>,
) -> std::result::Result<u32, String> {
    match attr(node, name).map(str::trim) {
        None | Some("") => default.ok_or_else(|| format!("missing {name}")),
        Some(v) => v
            .parse()
            .map_err(|_| format!("{name}=\"{v}\" is not a number")),
    }
}

fn parse_slot(node: XmlNode<'_>, is_slot: bool) -> std::result::Result<Slot, String> {
    let ty = attr(node, "type").unwrap_or("").trim();
    let load_type = LoadType::parse(ty).ok_or_else(|| format!("type=\"{ty}\" is not f or s"))?;
    let extensions: Vec<String> = if is_slot {
        let raw = attr(node, "ext").unwrap_or("");
        let v: Vec<String> = raw
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(|e| {
                let e = e.to_ascii_lowercase();
                if e.starts_with('.') {
                    e
                } else {
                    format!(".{e}")
                }
            })
            .collect();
        if v.is_empty() {
            return Err("<slot> without ext".to_string());
        }
        v
    } else {
        Vec::new()
    };
    let reset = match (attr(node, "reset_delay"), attr(node, "reset_hold")) {
        (None, None) => None,
        _ => Some(ResetItem {
            delay: parse_u32(node, "reset_delay", Some(0))?,
            hold: parse_u32(node, "reset_hold", Some(0))?,
        }),
    };
    Ok(Slot {
        extensions,
        load_type,
        index: parse_u32(node, "index", Some(0))?,
        delay: parse_u32(node, "delay", Some(1))?,
        reset,
        rbf: if is_slot {
            non_empty(attr(node, "rbf"))
        } else {
            None
        },
        setname: if is_slot {
            non_empty(attr(node, "setname"))
        } else {
            None
        },
        same_dir: if is_slot {
            attr(node, "same_dir").map(|v| v == "1")
        } else {
            None
        },
        romsets: is_slot && attr(node, "romsets") == Some("1"),
        min_build: if is_slot { parse_build(node)? } else { None },
    })
}

/// An entry of a core's menu: its type and index.
type MenuEntry = (LoadType, u32);

/// The slots of the catalogues before revision 2 that no entry of the
/// core's menu has: the core, the type and index written, then the entry's.
///
/// Main_MiSTer before 20261203 took the first entry of the menu for them,
/// which was the right one; since its cdae0f9 it loads nothing. The files of
/// `es_systems.cfg` are the user's (the installer keeps them), so they are
/// corrected as they are read. The right index works with every Main.
const CORRECTED_SLOTS: &[(&str, MenuEntry, MenuEntry)] = {
    use LoadType::{File, Mount};
    &[
        ("Arcadia", (File, 1), (File, 0)),
        ("Astrocade", (File, 1), (File, 0)),
        ("Atari5200", (Mount, 1), (File, 1)),
        ("AtariLynx", (File, 1), (File, 0)),
        ("CDi", (Mount, 1), (Mount, 0)),
        ("ChannelF", (File, 1), (File, 0)),
        ("ColecoAdam", (File, 1), (File, 0)),
        ("GBA", (File, 1), (File, 0)),
        ("GnW", (File, 1), (File, 0)),
        ("Jaguar", (File, 0), (File, 1)),
        ("NES", (File, 1), (File, 0)),
        ("S32X", (File, 1), (File, 0)),
        ("SNES", (File, 0), (File, 1)),
        ("VC4000", (File, 1), (File, 0)),
        ("VIC20", (Mount, 0), (Mount, 1)),
    ]
};

/// Gives `slot` the entry it means in the menu of `rbf` (the system's core,
/// or the slot's own), see [`CORRECTED_SLOTS`].
fn correct_slot(rbf: &str, slot: &mut Slot) {
    let rbf = slot.rbf.as_deref().unwrap_or(rbf);
    let core = rbf.rsplit('/').next().unwrap_or(rbf);
    let written = (slot.load_type, slot.index);
    // the core's cartridges: the first of two entries without a digit, where
    // the last one (SG-1000) wins; the Adam core plays them
    if core == "ColecoVision" && written == (LoadType::File, 1) {
        slot.rbf = Some("_Computer/ColecoAdam".to_string());
        slot.index = 0;
        return;
    }
    if let Some((_, _, right)) = CORRECTED_SLOTS
        .iter()
        .find(|(c, wrong, _)| *c == core && *wrong == written)
    {
        (slot.load_type, slot.index) = *right;
    }
}

/// Whether lowercase `name` ends with extension `ext` (`?` = any char).
fn ext_matches(name: &str, ext: &str) -> bool {
    let (n, e) = (name.as_bytes(), ext.as_bytes());
    n.len() > e.len()
        && n[n.len() - e.len()..]
            .iter()
            .zip(e)
            .all(|(a, b)| *b == b'?' || a == b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::pugixml::XmlDocument;

    /// Main 20261203 loads nothing for an index that no menu entry has: the
    /// slots of the earlier catalogues are read as the right ones, and the
    /// shipped file has none of them.
    #[test]
    fn slots_of_earlier_catalogues_are_corrected() {
        let index = |rbf: &str, slot: &str| {
            let s = parse(&format!(
                r#"<system><name>x</name><mister rbf="{rbf}">{slot}</mister></system>"#
            ))
            .unwrap()
            .unwrap();
            (s.slots[0].load_type, s.slots[0].index)
        };
        let f1 = r#"<slot ext=".a" type="f" index="1"/>"#;
        let f0 = r#"<slot ext=".a" type="f" index="0"/>"#;
        let s1 = r#"<slot ext=".a" type="s" index="1"/>"#;
        assert_eq!(index("_Console/NES", f1), (LoadType::File, 0));
        assert_eq!(index("_Console/NES", f0), (LoadType::File, 0));
        assert_eq!(index("_Console/SNES", f0), (LoadType::File, 1));
        assert_eq!(index("_Console/Atari5200", s1), (LoadType::File, 1));
        // other entries and other cores stay as written
        let bios = r#"<slot ext=".a" type="f" index="2"/>"#;
        assert_eq!(index("_Console/NES", bios), (LoadType::File, 2));
        assert_eq!(index("_Console/PSX", f1), (LoadType::File, 1));
        // the slot's own core counts
        let own = r#"<slot ext=".a" type="f" index="1" rbf="_Console/GBA"/>"#;
        assert_eq!(index("_Console/PSX", own), (LoadType::File, 0));
        let own = r#"<slot ext=".a" type="f" index="1" rbf="_Console/PSX"/>"#;
        assert_eq!(index("_Console/NES", own), (LoadType::File, 1));
        // the ColecoVision's cartridges go to the Adam core, not its SG-1000's
        let s = parse(
            r#"<system><name>x</name><mister rbf="_Console/ColecoVision">
            <slot ext=".col" type="f" index="1"/><slot ext=".sg" type="f" index="0"/>
            </mister></system>"#,
        );
        let slots = s.unwrap().unwrap().slots;
        assert_eq!(slots[0].rbf.as_deref(), Some("_Computer/ColecoAdam"));
        assert_eq!((slots[0].index, slots[1].index), (0, 0));
        assert_eq!(slots[1].rbf, None);
        // the one-slot shorthand
        let s = parse(
            r#"<system><name>x</name><mister rbf="_Console/SNES" type="f" index="0"/></system>"#,
        );
        assert_eq!(s.unwrap().unwrap().default_slot.unwrap().index, 1);

        let text = include_str!("../../../resources/mister/es_systems.cfg");
        for block in text.split("<mister ").skip(1) {
            let block = block.split("</mister>").next().unwrap();
            let value = |tag: &str, name: &str| {
                let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
                tag[at..].split('"').next().map(str::to_owned)
            };
            let Some(rbf) = value(block.split('>').next().unwrap(), "rbf") else {
                continue;
            };
            for tag in block.split("<slot ").skip(1) {
                let tag = tag.split('>').next().unwrap();
                let rbf = value(tag, "rbf").unwrap_or_else(|| rbf.clone());
                let written = (
                    LoadType::parse(&value(tag, "type").unwrap()).unwrap(),
                    value(tag, "index").unwrap().parse::<u32>().unwrap(),
                );
                assert!(
                    !CORRECTED_SLOTS
                        .iter()
                        .any(|(c, wrong, _)| rbf.ends_with(&format!("/{c}")) && *wrong == written),
                    "{rbf}: {tag}"
                );
            }
        }
    }

    fn parse(xml: &str) -> Result<Option<MisterSpec>> {
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        MisterSpec::from_system_node(doc.document_element().unwrap())
    }

    fn mgl_of(plan: LaunchPlan) -> Mgl {
        match plan {
            LaunchPlan::Mgl(m) => m,
            LaunchPlan::Direct(p) => panic!("direct {}", p.display()),
        }
    }

    const NES: &str = r#"<system>
        <name>nes</name>
        <path>/media/fat/games/NES</path>
        <mister rbf="_Console/NES" folder="NES, Famicom">
          <slot ext=".nes .unf" type="f" index="0" delay="2"/>
          <slot ext="FDS" type="F" index="0" delay="2" setname="FDS"/>
          <option name="Region" value="NTSC" default="1"/>
        </mister>
      </system>"#;

    #[test]
    fn system_without_mister_element() {
        assert_eq!(parse("<system><name>x</name></system>").unwrap(), None);
    }

    #[test]
    fn parses_slots_and_attributes() {
        let s = parse(NES).unwrap().unwrap();
        assert_eq!(s.system, "nes");
        assert_eq!(s.mode, LaunchMode::Mgl);
        assert_eq!(s.rbf.as_deref(), Some("_Console/NES"));
        assert_eq!(s.folders, ["NES", "Famicom"]);
        assert_eq!(s.slots.len(), 2);
        assert_eq!(s.slots[0].extensions, [".nes", ".unf"]);
        assert_eq!(s.slots[1].extensions, [".fds"]);
        assert_eq!(s.slots[1].load_type, LoadType::File);
        assert_eq!(s.slots[1].setname.as_deref(), Some("FDS"));
        assert_eq!(s.default_slot, None);
        assert_eq!(s.options.len(), 1);
    }

    #[test]
    fn plan_builds_the_mgl_of_the_matching_slot() {
        let s = parse(NES).unwrap().unwrap();
        let m = mgl_of(
            s.plan(
                Path::new("/media/fat/games/NES/Zelda.NES"),
                PathStyle::Absolute,
            )
            .unwrap(),
        );
        assert_eq!(m.rbf, "_Console/NES");
        assert_eq!(m.setname, None);
        assert_eq!(
            m.to_xml().unwrap(),
            "<mistergamedescription>\n\
             \t<rbf>_Console/NES</rbf>\n\
             \t<file delay=\"2\" type=\"f\" index=\"0\" path=\"/media/fat/games/NES/Zelda.NES\"/>\n\
             \t<option name=\"Region\" value=\"NTSC\" default=\"1\"/>\n\
             </mistergamedescription>\n"
        );
        let fds = mgl_of(
            s.plan(
                Path::new("/media/usb0/games/NES/Metroid.fds"),
                PathStyle::Absolute,
            )
            .unwrap(),
        );
        assert_eq!(fds.setname.as_deref(), Some("FDS"));
        assert!(matches!(
            s.plan(Path::new("/x/readme.txt"), PathStyle::Absolute),
            Err(MisterError::NoSlot { .. })
        ));
    }

    #[test]
    fn shorthand_default_slot_and_reset() {
        let s = parse(
            r#"<system><name>atarijaguar</name>
               <mister rbf="_Console/Jaguar" type="f" index="1" delay="1" reset_delay="1" reset_hold="1"/>
               </system>"#,
        )
        .unwrap()
        .unwrap();
        let m = mgl_of(
            s.plan(Path::new("/g/Doom.j64"), PathStyle::Absolute)
                .unwrap(),
        );
        assert_eq!(
            m.items,
            vec![
                Item::File(FileItem {
                    delay: 1,
                    load_type: LoadType::File,
                    index: 1,
                    path: "/g/Doom.j64".into()
                }),
                Item::Reset(ResetItem { delay: 1, hold: 1 }),
            ]
        );
    }

    #[test]
    fn longest_extension_and_wildcards_win() {
        let s = parse(
            r#"<system><name>x</name><mister rbf="_Other/X" type="s" index="9">
                 <slot ext=".png" type="f" index="1"/>
                 <slot ext=".p8.png" type="s" index="0"/>
                 <slot ext=".e??" type="f" index="3"/>
                 <slot ext=".png" type="f" index="7"/>
               </mister></system>"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(s.select_slot(Path::new("/a/cart.p8.png")).unwrap().index, 0);
        assert_eq!(s.select_slot(Path::new("/a/pic.png")).unwrap().index, 1);
        assert_eq!(s.select_slot(Path::new("/a/prog.E01")).unwrap().index, 3);
        // Unclaimed extension: the default slot from <mister>'s attributes.
        let d = s.select_slot(Path::new("/a/disk.dsk")).unwrap();
        assert_eq!((d.load_type, d.index, d.delay), (LoadType::Mount, 9, 1));
        assert!(s.select_slot(Path::new("/a/png")).is_some()); // default slot
    }

    #[test]
    fn direct_mode_and_direct_extensions() {
        let s = parse(r#"<system><name>arcade</name><mister mode="direct"/></system>"#)
            .unwrap()
            .unwrap();
        assert_eq!(
            s.plan(
                Path::new("/media/fat/_Arcade/Pac-Man.mra"),
                PathStyle::Absolute
            )
            .unwrap(),
            LaunchPlan::Direct("/media/fat/_Arcade/Pac-Man.mra".into())
        );
        let nes = parse(NES).unwrap().unwrap();
        assert_eq!(
            nes.plan(
                Path::new("/media/fat/games/NES/Game.MGL"),
                PathStyle::Absolute
            )
            .unwrap(),
            LaunchPlan::Direct("/media/fat/games/NES/Game.MGL".into())
        );
    }

    /// `browse="main"`: listed as Main's Cores menu; the top folders left
    /// to other systems are compared without case.
    #[test]
    fn main_browse_attribute() {
        let s = parse(r#"<system><name>c</name><mister mode="direct" browse="main"/></system>"#)
            .unwrap()
            .unwrap();
        let mut browse = s.browse.clone().unwrap();
        assert!(browse.skip.is_empty());
        browse.skip = vec!["_Arcade".into()];
        assert!(browse.skips("_ARCADE"));
        assert!(!browse.skips("_Console"));
        assert_eq!(
            s.plan(
                Path::new("/media/fat/_Computer/AtariST_20240101.rbf"),
                PathStyle::Absolute
            )
            .unwrap(),
            LaunchPlan::Direct("/media/fat/_Computer/AtariST_20240101.rbf".into())
        );
        assert_eq!(parse(NES).unwrap().unwrap().browse, None);
        let blank = parse(r#"<system><name>c</name><mister mode="direct" browse=" "/></system>"#);
        assert_eq!(blank.unwrap().unwrap().browse, None);
    }

    /// The shipped Main's Cores menu systems: Main's favorites and root,
    /// direct launches of every listed extension, no scraper platform; the
    /// arcade system lists `_Arcade`'s MGLs too.
    #[test]
    fn shipped_main_browsers() {
        let xml = include_str!("../../../resources/mister/es_systems.cfg");
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let list = doc.document_element().unwrap();
        let system = |name: &str| {
            list.children_named("system")
                .find(|s| s.child("name").is_some_and(|n| n.text().get() == name))
                .unwrap_or_else(|| panic!("{name}"))
        };
        let text = |s: XmlNode<'_>, t: &str| s.child(t).map_or("", |n| n.text().get()).to_owned();
        for (name, path) in [
            ("misterfavorites", "/media/fat/_@Favorites"),
            ("mistercores", "/media/fat"),
        ] {
            let s = system(name);
            assert_eq!(text(s, "path"), path);
            assert_eq!(text(s, "platform"), "ignore");
            assert_eq!(text(s, "theme"), name);
            let spec = MisterSpec::from_system_node(s).unwrap().unwrap();
            assert_eq!(spec.mode, LaunchMode::Direct);
            assert!(spec.browse.is_some(), "{name}");
            assert!(spec.folders.is_empty(), "{name}: Main's root only");
            let exts: Vec<String> = text(s, "extension")
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect();
            for ext in [".rbf", ".mra", ".mgl"] {
                assert!(exts.iter().any(|e| e == ext), "{name}: {ext}");
            }
        }
        let arcade = text(system("arcade"), "extension");
        assert!(arcade.split_whitespace().any(|e| e == ".mgl"), "{arcade}");
        // the ao486 MGL collections: game systems of Batocera's theme
        // folders, scraped as DOS and Windows games, out of Main's Cores menu
        for (name, path, folders, platform) in [
            ("dos", "/media/fat/_DOS Games", &[][..], "pc"),
            (
                "windows",
                "/media/fat/_Win 3.1 Games",
                &["_Win 95 Games", "_W95 Games"][..],
                "windows, windows3x",
            ),
        ] {
            let s = system(name);
            assert_eq!(text(s, "path"), path);
            assert_eq!(text(s, "platform"), platform);
            assert_eq!(text(s, "theme"), name);
            assert_eq!(text(s, "extension"), ".mgl .MGL");
            let spec = MisterSpec::from_system_node(s).unwrap().unwrap();
            assert_eq!(spec.mode, LaunchMode::Direct);
            assert!(spec.browse.is_some(), "{name}");
            assert_eq!(spec.folders, folders, "{name}");
        }
        // no other system lists Main's folders
        let browsers = list
            .children_named("system")
            .filter(|s| {
                MisterSpec::from_system_node(*s)
                    .unwrap()
                    .is_some_and(|m| m.browse.is_some())
            })
            .count();
        assert_eq!(browsers, 4);
    }

    /// The slots added in catalogue revision 3, checked against each core's
    /// `CONF_STR`; the N-Gage's writable firmware drives (`boot0.vhd`,
    /// `boot1.vhd`, `c.vhd`, `pmm.vhd`) are no games.
    #[test]
    fn shipped_slots_of_revision_3() {
        let xml = include_str!("../../../resources/mister/es_systems.cfg");
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let list = doc.document_element().unwrap();
        let system = |name: &str| {
            let s = list
                .children_named("system")
                .find(|s| s.child("name").is_some_and(|n| n.text().get() == name))
                .unwrap();
            let ext = s.child("extension").unwrap().text().get().to_owned();
            (MisterSpec::from_system_node(s).unwrap().unwrap(), ext)
        };
        // S0 floppy A; S2 the first hard disk, taken into account at a reset
        let (pc, _) = system("pcat286");
        let slot = |name: &str| pc.select_slot(Path::new(name)).unwrap();
        assert_eq!(pc.rbf.as_deref(), Some("_Computer/PCAT-286"));
        assert_eq!((slot("a.IMG").index, slot("a.IMG").reset), (0, None));
        assert_eq!(slot("dos.vhd").index, 2);
        assert_eq!(slot("dos.vhd").reset, Some(ResetItem { delay: 1, hold: 0 }));
        let (ngage, ext) = system("ngage");
        assert!(!ext.to_ascii_lowercase().contains(".vhd"));
        assert_eq!(ngage.select_slot(Path::new("a.img")).unwrap().index, 4);
        let (apple, _) = system("lisa");
        assert_eq!(apple.folders, ["Apple-Lisa", "LISA"]);
        assert_eq!(apple.aliases, ["LISA"]);
        assert_eq!(apple.select_slot(Path::new("a.dc42")).unwrap().index, 1);
        let (mac, _) = system("macppc");
        assert_eq!(mac.rbf.as_deref(), Some("_Computer/MacPPC7300OC"));
        assert_eq!(mac.cores[0].rbf, "_Computer/MacPPC7300");
    }

    /// A mounted image goes to the drive its content asks for.
    #[test]
    fn a_disk_image_is_mounted_in_the_drive_of_its_kind() {
        let s = parse(
            r#"<system><name>apple2gs</name><mister rbf="_Computer/Apple-IIgs">
               <slot ext=".po" type="s" index="0" delay="1"/></mister></system>"#,
        )
        .unwrap()
        .unwrap();
        let t = tempfile::tempdir().unwrap();
        let rom = t.path().join("System.po");
        std::fs::write(&rom, vec![0u8; 819_200]).unwrap();
        let index = |rom: &Path| match s.plan(rom, PathStyle::Absolute).unwrap() {
            LaunchPlan::Mgl(m) => match &m.items[0] {
                Item::File(f) => f.index,
                Item::Reset(_) => unreachable!(),
            },
            LaunchPlan::Direct(_) => unreachable!(),
        };
        assert_eq!(index(&rom), 2);
        assert_eq!(index(Path::new("/none/System.po")), 0);
    }

    /// Every system started through an MGL lists the MGL files of its
    /// folder (Degauss's systems do); they are loaded as they are.
    #[test]
    fn shipped_systems_list_mgl_files() {
        let xml = include_str!("../../../resources/mister/es_systems.cfg");
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let list = doc.document_element().unwrap();
        let mut count = 0;
        for s in list.children_named("system") {
            let spec = MisterSpec::from_system_node(s).unwrap().unwrap();
            let ext = s.child("extension").unwrap().text().get();
            assert!(
                ext.split_whitespace().any(|e| e == ".mgl")
                    && ext.split_whitespace().any(|e| e == ".MGL"),
                "{}: {ext}",
                spec.system
            );
            assert_eq!(
                spec.plan(
                    Path::new("/media/fat/games/X/Hack.mgl"),
                    PathStyle::Absolute
                )
                .unwrap(),
                LaunchPlan::Direct("/media/fat/games/X/Hack.mgl".into())
            );
            count += 1;
        }
        assert!(count > 90, "{count}");
    }

    #[test]
    fn invalid_specs() {
        for xml in [
            r#"<system><name>a</name><mister type="f"/></system>"#,
            r#"<system><name>a</name><mister rbf="_Console/A"/></system>"#,
            r#"<system><name>a</name><mister rbf="_Console/A" type="x"/></system>"#,
            r#"<system><name>a</name><mister rbf="_Console/A"><slot type="f"/></mister></system>"#,
            r#"<system><name>a</name><mister rbf="_Console/A" type="f" index="one"/></system>"#,
            r#"<system><name>a</name><mister mode="tape"/></system>"#,
            r#"<system><name>a</name><mister mode="direct" browse="osd"/></system>"#,
            r#"<system><name>a</name><mister rbf="R" type="f"><option name="x"/></mister></system>"#,
        ] {
            assert!(
                matches!(parse(xml), Err(MisterError::InvalidSpec(_))),
                "{xml}"
            );
        }
    }

    /// The launcher names the home: ES's `getHomePath` takes the binary's
    /// folder before `$HOME` when it holds `.emulationstation/es_systems.cfg`,
    /// so `MS_BIN` from another install ran on that install's home (its
    /// systems, settings and log) instead of `MS_DIR`.
    #[test]
    fn launcher_passes_the_home_folder() {
        let script = include_str!("../../../resources/mister/misterstation.sh");
        let start = script
            .lines()
            .find(|l| l.contains("setsid \"$MS_BIN\""))
            .expect("the start line");
        assert!(
            start.contains("\"$MS_BIN\" --home \"$MS_DIR\" $MS_ARGS"),
            "{start}"
        );
    }

    /// `install.sh` puts MiSTerStation's menu core beside the binary, where
    /// it is loaded from, and never writes the official `menu.rbf`.
    #[test]
    fn install_copies_the_menu_core_next_to_the_binary() {
        let script = include_str!("../../../resources/mister/install.sh");
        assert!(
            script.contains(
                r#"install -m 0644 "$SRC/misterstation-menu.rbf" "$MS_DIR/misterstation-menu.rbf""#
            ),
            "install.sh installs the menu core where MiSTerStation loads it"
        );
        assert!(
            !script.contains("/media/fat/menu.rbf"),
            "the official menu core is never written"
        );
    }

    /// `--stop` finds a binary started under another file name (a test
    /// build in `MS_BIN`): the pid file records the binary's path and the
    /// check reads `/proc/PID/exe`, not `comm` (which is the file name).
    #[test]
    fn launcher_records_the_started_binary() {
        let script = include_str!("../../../resources/mister/misterstation.sh");
        assert!(
            script.contains(r#""$!" "$(readlink -f "$MS_BIN")" >"$PIDFILE""#),
            "the pid file records the binary"
        );
        assert!(
            script.contains(r#"readlink "/proc/$pid/exe""#),
            "running_pid checks the executable"
        );
    }

    /// The shipped catalogue passes the rules every catalogue passes
    /// before it is installed (`catalogue::validate`: unique names, ES's
    /// required elements, known platforms, every extension reaching a
    /// slot, the archive systems, one-digit indexes, delays of 1 to 3
    /// seconds, cores under the distributions' folders, the games folder
    /// first in `folder=`, no extension claimed twice, a folder's archives
    /// listed by one system); and what it holds.
    #[test]
    fn shipped_es_systems_cfg_is_valid() {
        let xml = include_str!("../../../resources/mister/es_systems.cfg");
        let summary = super::super::catalogue::validate(xml).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            summary.names.len() >= 60,
            "only {} systems",
            summary.names.len()
        );
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let list = doc.document_element().unwrap();
        let mut zipped = 0;
        let mut sevens = 0;
        let mut discs = Vec::new();
        let mut romset_systems = Vec::new();
        let mut themes = std::collections::HashSet::new();
        for sys in list.children_named("system") {
            let child = |t: &str| sys.child(t).map_or("", |n| n.text().get()).to_string();
            let name = child("name");
            themes.insert(child("theme"));
            let spec = MisterSpec::from_system_node(sys).unwrap().unwrap();
            if spec.lists_romsets() {
                romset_systems.push(name.clone());
            }
            for ext in child("extension").split_whitespace() {
                if ext.eq_ignore_ascii_case(".zip") {
                    // Main's ROM sets share these folders
                    assert!(
                        !["neogeo", "neogeocd", "arcade"].contains(&name.as_str()),
                        "{name}"
                    );
                    zipped += 1;
                    if super::super::unpack::may_unpack(&spec, Path::new("/g/x.zip")) {
                        discs.push(name.clone());
                    }
                } else if ext.eq_ignore_ascii_case(".7z") || ext.eq_ignore_ascii_case(".gz") {
                    sevens += 1;
                }
            }
        }
        assert!(!themes.contains(""));
        // the Neo Geo core loads the sets its romsets.xml names (zips, folders)
        assert_eq!(romset_systems, ["neogeo", "neogeomvs"]);
        // .zip and .ZIP, .7z and .7Z, .gz and .GZ: the same systems
        assert_eq!(zipped, 2 * 55);
        assert_eq!(sevens, 2 * zipped);
        assert_eq!(
            discs,
            [
                "segacd",
                "segacd",
                "saturn",
                "saturn",
                "psx",
                "psx",
                "pcenginecd",
                "pcenginecd",
                "pcfx",
                "pcfx",
                "3do",
                "3do",
                "cdimono1",
                "cdimono1",
                "amigacd32",
                "amigacd32"
            ]
        );
    }

    /// An archive's extension (lowercase): `.zip`, `.7z`, `.gz`.
    fn is_archive(ext: &str) -> bool {
        [".zip", ".7z", ".gz"].contains(&ext)
    }

    /// Zips are opaque to the folder scan: a zip in a folder two systems
    /// scan would be listed by both. Systems with the same `<path>`: one
    /// of them lists zips (a Game Boy Color zip under Game Boy, never also
    /// under Game Boy Color and Mega Duck). A `folder=` another system
    /// borrows on a merged drive: the folder's archives stay with the
    /// system whose `<path>` it is (`system_data::assign_archive_owners`,
    /// at run time), and the system borrowing it keeps its own folder's.
    /// The system listing a folder's zips launches every cartridge of the
    /// others (their slots, with their setname), and a system listing zips
    /// reaches an explicit slot for each of its own extensions, never the
    /// default slot. A system unpacking discs lists the images it unpacks,
    /// so the unpacked game stays where its entry was.
    #[test]
    fn shipped_zips_are_listed_by_one_system_per_folder() {
        use std::collections::HashMap;
        // folder (lowercase) -> systems scanning it: (name, lists zips,
        // extensions, the folder is its <path>)
        type Scan = (String, bool, Vec<String>, bool);
        let unpack_exts = &super::super::unpack::DISC_ENTRY_EXTENSIONS;
        let xml = include_str!("../../../resources/mister/es_systems.cfg");
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let list = doc.document_element().unwrap();
        let mut folders: HashMap<String, Vec<Scan>> = HashMap::new();
        let mut specs = HashMap::new();
        for sys in list.children_named("system") {
            let child = |t: &str| sys.child(t).map_or("", |n| n.text().get()).to_string();
            let name = child("name");
            let exts: Vec<String> = child("extension")
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect();
            let zips = exts.iter().any(|e| is_archive(e));
            let spec = MisterSpec::from_system_node(sys).unwrap().unwrap();
            let own = child("path")
                .rsplit('/')
                .next()
                .unwrap()
                .to_ascii_lowercase();
            folders
                .entry(own.clone())
                .or_default()
                .push((name.clone(), zips, exts.clone(), true));
            for f in &spec.folders {
                let f = f.to_ascii_lowercase();
                if f != own {
                    folders
                        .entry(f)
                        .or_default()
                        .push((name.clone(), zips, exts.clone(), false));
                }
            }
            if zips {
                for ext in exts.iter().filter(|e| !is_archive(e)) {
                    let game = format!("game{ext}");
                    assert!(
                        spec.has_slot_for(&game)
                            || spec.mounts(&game, unpack_exts)
                            || DIRECT_EXTENSIONS.contains(&ext.as_str()),
                        "{name}: {ext} has no slot of its own"
                    );
                }
                // what it unpacks, it lists
                for ext in unpack_exts {
                    if spec.mounts(&format!("game{ext}"), unpack_exts) {
                        assert!(exts.contains(&(*ext).to_owned()), "{name}: {ext}");
                    }
                }
            }
            specs.insert(name, spec);
        }
        for (folder, systems) in &folders {
            let own_listing: Vec<_> = systems.iter().filter(|s| s.1 && s.3).collect();
            assert!(
                own_listing.len() <= 1,
                "{folder}: zips listed by {own_listing:?}"
            );
            // the run-time owner: the system whose <path> it is, else the
            // first scanning it
            let Some(owner) = own_listing
                .first()
                .copied()
                .or_else(|| systems.iter().find(|s| s.1))
                .map(|s| s.0.clone())
            else {
                continue;
            };
            let spec = &specs[&owner];
            for (other, _, exts, _) in systems {
                // (an MGL is loaded as it is, never from a zip)
                for ext in exts.iter().filter(|e| !is_archive(e) && *e != ".mgl") {
                    let game = format!("game{ext}");
                    // a disc of another system is not unpacked here
                    if unpack_exts.contains(&ext.as_str()) && !spec.mounts(&game, unpack_exts) {
                        continue;
                    }
                    assert!(
                        spec.has_slot_for(&game),
                        "{folder}: {owner} cannot launch {other}'s {ext} from a zip"
                    );
                }
            }
        }
        // the shared folders' zips launch with the other system's setname
        let gb = &specs["gb"];
        let gbc = gb
            .select_slot(Path::new("/g/GAMEBOY/x.zip/Tetris DX.gbc"))
            .unwrap();
        assert_eq!(gbc.setname.as_deref(), Some("GBC"));
        let fds = specs["nes"]
            .select_slot(Path::new("/g/NES/x.zip/Zelda.fds"))
            .unwrap();
        assert_eq!(fds.setname.as_deref(), Some("FDS"));
        // SG-1000 lists the zips of its own folder
        assert!(folders["sg1000"].iter().any(|s| s.0 == "sg-1000" && s.1));
        // a Jaguar CD disc is not unpacked by the Jaguar system
        assert!(!super::super::unpack::may_unpack(
            &specs["atarijaguar"],
            Path::new("/g/Jaguar/x.zip")
        ));
    }
}
