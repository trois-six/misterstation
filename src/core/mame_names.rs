//! Port of `es-core/src/MameNames.{h,cpp}`: MAME short names to real game
//! names (`resources/mamenames.xml`), and the BIOS / device sets hidden from
//! gamelists (`mamebioses.xml`, `mamedevices.xml`).
//!
//! ES's `MameNames*` singleton becomes a process-wide instance behind
//! [`init`], [`deinit`] and the lookup functions.
//!
//! # Additions (Batocera)
//!
//! Batocera's `MameNames` (re-implemented from its behavior) replaces ES's
//! three files with two of its own (MIT, see `LICENSES/batocera-data.txt`):
//!
//! * `resources/arcaderoms.xml` (3.5 MB, 53k sets): display names, BIOS
//!   and device sets, vertical games;
//! * `resources/gamesdb.xml` (211 KB): light-gun, wheel, trackball and
//!   spinner games, per system (`arcade` for MAME sets, matched exactly;
//!   other systems matched on a normalized file name containing the id).
//!
//! Both are merged with ES's lists: for a set ES's files know (in any of
//! the three), ES's answer is kept, so RetroPie's names and hidden sets
//! are unchanged; for any other set (newer MAME sets, or no ES files) the
//! Batocera database answers ([`get_real_name`], [`is_bios`],
//! [`is_device`]). The vertical flag ([`is_vertical`]) and the input
//! device flags ([`input_flags`], [`is_lightgun`]...) are Batocera's
//! only.
//!
//! Cost, free when unused: neither file is read until a lookup needs it.
//! `gamesdb.xml` is parsed once (6 ms on the development PC, ~60 ms
//! estimated on the DE10-Nano) into a table of ~2,900 ids (~100 KB).
//! `arcaderoms.xml` is parsed once, and only for arcade lookups ES's files
//! cannot answer, into one string arena (2.2 MB) and a sorted array of
//! 12-byte records (0.6 MB): 2.8 MB resident, ~11 MB more at the peak
//! while the XML document exists, 0.1 s on the development PC (~1 s
//! estimated on the DE10-Nano); Batocera keeps ~8 MB of hash map. A
//! lookup is a binary search. The input flags of a non-arcade game cost one scan of
//! its system's ids (a few microseconds); callers cache them per game.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use crate::core::resources::resource_manager;
use crate::core::test_lock;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};

/// A list of names of one of ES's files, in file order (ES's
/// `std::vector<std::string>`, and either half of its `NamePair`s): the
/// names follow each other in one string, `ends[i]` is where the `i`-th
/// one ends. Two allocations for the whole list instead of one per name,
/// and a lookup borrows the name.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct NameList {
    text: String,
    ends: Vec<u32>,
}

impl NameList {
    /// A list with room for `count` names of `bytes` bytes in all.
    fn with_capacity(count: usize, bytes: usize) -> Self {
        Self {
            text: String::with_capacity(bytes),
            ends: Vec::with_capacity(count),
        }
    }

    fn len(&self) -> usize {
        self.ends.len()
    }

    /// Appends a name (`push_back`). The text of a list stays below 4 GB:
    /// a name past that is dropped (ES's resource files are a few MB).
    fn push(&mut self, name: &str) {
        let Ok(end) = u32::try_from(self.text.len() + name.len()) else {
            return;
        };
        self.text.push_str(name);
        self.ends.push(end);
    }

    /// The `i`-th name.
    fn get(&self, i: usize) -> &str {
        let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.text[start..self.ends[i] as usize]
    }

    /// ES's binary search (`getRealName`'s loop, `find`): the position of
    /// `name`, assuming the list is sorted by `strcmp`.
    fn find(&self, name: &str) -> Option<usize> {
        let mut start = 0;
        let mut end = self.len();

        while start < end {
            let index = (start + end) / 2;
            match self.get(index).as_bytes().cmp(name.as_bytes()) {
                std::cmp::Ordering::Less => start = index + 1,
                std::cmp::Ordering::Greater => end = index,
                std::cmp::Ordering::Equal => return Some(index),
            }
        }

        None
    }

    /// The list of the names `names()` yields, sized exactly (two passes
    /// over the parsed document, no reallocation).
    fn collect<'a, I>(names: impl Fn() -> I) -> Self
    where
        I: Iterator<Item = &'a str>,
    {
        let (count, bytes) = names().fold((0, 0), |(c, b), s| (c + 1, b + s.len()));
        let mut list = Self::with_capacity(count, bytes);
        for name in names() {
            list.push(name);
        }
        list
    }
}

/// `class MameNames`.
///
/// ES keeps one `std::string` per name: with the bundled files, 81k
/// strings, as many allocations at start-up and about 1.8 MB of heap. The
/// names are kept here in [`NameList`]s (8 allocations in all, 1 MB), with
/// the same lookups: the same binary searches over the same file order.
#[derive(Debug, Default)]
pub struct MameNames {
    /// `mNamePairs`' `mameName`s.
    mame_names: NameList,
    /// `mNamePairs`' `realName`s (same indices).
    real_names: NameList,
    mame_bioses: NameList,
    mame_devices: NameList,
    /// Every name of the three lists, sorted (positions: list in the two
    /// high bits, index in the list), built on the first lookup ES's
    /// binary search misses: ES's files are not entirely sorted, so the
    /// search misses names they list.
    known: Option<Vec<u32>>,
}

/// `MameNames::sInstance`.
static INSTANCE: Mutex<Option<MameNames>> = Mutex::new(None);

fn instance() -> MutexGuard<'static, Option<MameNames>> {
    INSTANCE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `MameNames::init`.
pub fn init() {
    test_lock::assert_held("mame_names::init");
    let mut instance = instance();
    if instance.is_none() {
        *instance = Some(MameNames::new());
    }
} // init

/// `MameNames::deinit`.
pub fn deinit() {
    test_lock::assert_held("mame_names::deinit");
    *instance() = None;
} // deinit

/// `MameNames::getInstance()` for the duration of `f` (created on first
/// use like ES).
fn with<R>(f: impl FnOnce(&mut MameNames) -> R) -> R {
    let mut instance = instance();
    f(instance.get_or_insert_with(MameNames::new))
} // getInstance

/// `MameNames::getInstance()->getRealName(name)`: ES's real name of a set
/// ES's files know, otherwise Batocera's display name (the name itself
/// when neither knows it, or for a BIOS / device set).
pub fn get_real_name(mame_name: &str) -> String {
    if let Some(name) = with(|m| m.knows(mame_name).then(|| m.get_real_name(mame_name))) {
        return name;
    }
    match arcade_roms().display_name(mame_name) {
        Some(name) if !name.is_empty() => name.to_owned(),
        Some(_) => mame_name.to_owned(),
        None => match games_db().arcade_name(mame_name) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => mame_name.to_owned(),
        },
    }
}

/// `MameNames::getInstance()->isBios(name)`: ES's answer for a set ES's
/// files know, otherwise Batocera's BIOS flag.
pub fn is_bios(bios_name: &str) -> bool {
    with(|m| m.knows(bios_name).then(|| m.is_bios(bios_name)))
        .unwrap_or_else(|| arcade_roms().flags(bios_name).contains(ArcadeRomType::BIOS))
}

/// `MameNames::getInstance()->isDevice(name)`: ES's answer for a set ES's
/// files know, otherwise Batocera's device flag.
pub fn is_device(device_name: &str) -> bool {
    with(|m| m.knows(device_name).then(|| m.is_device(device_name))).unwrap_or_else(|| {
        arcade_roms()
            .flags(device_name)
            .contains(ArcadeRomType::DEVICE)
    })
}

/// Batocera's `isBiosOrDevice(name)`: a set hidden from arcade gamelists.
pub fn is_bios_or_device(name: &str) -> bool {
    is_bios(name) || is_device(name)
}

/// Parses `xmlpath` (`doc.load_file`) and reads its top-level nodes with
/// `f`; `None` (after logging like ES) when the file is unreadable or
/// invalid.
fn parse_file<T>(xmlpath: &str, f: impl FnOnce(XmlNode<'_>) -> T) -> Option<T> {
    log::info!("Parsing XML file \"{xmlpath}\"...");

    let mut doc = XmlDocument::new();
    let result = doc.load_file(xmlpath);

    if !result.ok() {
        log::error!(
            "Error parsing XML file \"{xmlpath}\"!\n\t{}",
            result.description()
        );
        return None;
    }

    Some(f(doc.root()))
}

/// `node.child(name).text().get()`.
fn child_text<'a>(node: XmlNode<'a>, name: &str) -> &'a str {
    node.child(name).map_or("", |n| n.text().get())
}

impl MameNames {
    /// `MameNames::MameNames`: reads the three resource files in order and
    /// stops at the first one missing or invalid.
    fn new() -> Self {
        let mut names = MameNames::default();

        let xmlpath = resource_manager::get_resource_path(":/mamenames.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some((mame_names, real_names)) = parse_file(&xmlpath, |root| {
            let games = || root.children_named("game");
            (
                NameList::collect(|| games().map(|game_node| child_text(game_node, "mamename"))),
                NameList::collect(|| games().map(|game_node| child_text(game_node, "realname"))),
            )
        }) else {
            return names;
        };
        names.mame_names = mame_names;
        names.real_names = real_names;

        // Read bios
        let xmlpath = resource_manager::get_resource_path(":/mamebioses.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(bioses) = parse_file(&xmlpath, |root| {
            NameList::collect(|| {
                root.children_named("bios")
                    .map(|bios_node| bios_node.text().get())
            })
        }) else {
            return names;
        };
        names.mame_bioses = bioses;

        // Read devices
        let xmlpath = resource_manager::get_resource_path(":/mamedevices.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(devices) = parse_file(&xmlpath, |root| {
            NameList::collect(|| {
                root.children_named("device")
                    .map(|device_node| device_node.text().get())
            })
        }) else {
            return names;
        };
        names.mame_devices = devices;

        names
    } // MameNames

    /// `getRealName`: binary search over the file order.
    ///
    /// ES quirk: the search assumes `mamenames.xml` is sorted by `strcmp`;
    /// an entry out of order may not be found.
    pub fn get_real_name(&self, mame_name: &str) -> String {
        match self.mame_names.find(mame_name) {
            Some(index) => self.real_names.get(index).to_owned(),
            None => mame_name.to_owned(),
        }
    } // getRealName

    /// Whether ES's files know `name` (a game, BIOS or device set): ES's
    /// answers are kept for these sets.
    fn knows(&mut self, name: &str) -> bool {
        if self.mame_names.find(name).is_some()
            || self.mame_bioses.find(name).is_some()
            || self.mame_devices.find(name).is_some()
        {
            return true;
        }
        if self.known.is_none() {
            let mut known: Vec<u32> = (0..self.mame_names.len() as u32)
                .chain((0..self.mame_bioses.len() as u32).map(|i| 1 << 30 | i))
                .chain((0..self.mame_devices.len() as u32).map(|i| 2 << 30 | i))
                .collect();
            // the files are sorted but for a few names: the stable sort
            // merges their runs (126k string comparisons for the bundled
            // files, 722k for the unstable sort; only membership is read,
            // so the order of equal names does not matter)
            known.sort_by(|&a, &b| self.known_name(a).cmp(self.known_name(b)));
            self.known = Some(known);
        }
        self.known
            .as_deref()
            .unwrap_or_default()
            .binary_search_by(|&k| self.known_name(k).cmp(name))
            .is_ok()
    }

    /// The name at a position of [`MameNames::known`].
    fn known_name(&self, position: u32) -> &str {
        let index = (position & ((1 << 30) - 1)) as usize;
        match position >> 30 {
            0 => self.mame_names.get(index),
            1 => self.mame_bioses.get(index),
            _ => self.mame_devices.get(index),
        }
    }

    /// `isBios`.
    pub fn is_bios(&self, bios_name: &str) -> bool {
        self.mame_bioses.find(bios_name).is_some()
    } // isBios

    /// `isDevice`.
    pub fn is_device(&self, device_name: &str) -> bool {
        self.mame_devices.find(device_name).is_some()
    } // isDevice
}

// Batocera's arcade ROM and games databases ------------------------------------

/// Batocera's `ArcadeRomType` flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ArcadeRomType(pub u8);

impl ArcadeRomType {
    pub const NONE: Self = Self(0);
    pub const VERTICAL: Self = Self(1);
    pub const LIGHTGUN: Self = Self(2);
    pub const WHEEL: Self = Self(4);
    pub const BIOS: Self = Self(8);
    pub const DEVICE: Self = Self(16);
    pub const TRACKBALL: Self = Self(32);
    pub const SPINNER: Self = Self(64);
    /// The input device flags ([`input_flags`]).
    pub const INPUTS: Self = Self(2 | 4 | 32 | 64);

    /// `hasFlag(a, b)`: every flag of `flag` is set.
    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }
}

impl std::ops::BitOr for ArcadeRomType {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for ArcadeRomType {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitAnd for ArcadeRomType {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

/// One set of `arcaderoms.xml`: its id and display name follow each other
/// in [`ArcadeRoms::arena`].
#[derive(Debug, Clone, Copy)]
struct RomEntry {
    start: u32,
    id_len: u16,
    name_len: u16,
    flags: ArcadeRomType,
}

/// The sets of `arcaderoms.xml` (the part of Batocera's `mArcadeRoms` read
/// from it), sorted by id.
#[derive(Debug, Default)]
pub struct ArcadeRoms {
    arena: String,
    entries: Vec<RomEntry>,
}

impl ArcadeRoms {
    /// Reads `arcaderoms.xml` (the first part of Batocera's `MameNames()`).
    fn load_file(xmlpath: &str) -> Self {
        let mut doc = XmlDocument::new();
        let result = doc.load_file(xmlpath);
        if !result.ok() {
            log::error!(
                "Error parsing XML file \"{xmlpath}\"!\n\t{}",
                result.description()
            );
            return Self::default();
        }
        log::info!("Parsing XML file \"{xmlpath}\"...");
        Self::from_document(&doc, xmlpath)
    }

    /// Reads the text of an `arcaderoms.xml`.
    #[cfg(test)]
    fn load_string(xml: &str) -> Self {
        let mut doc = XmlDocument::new();
        if !doc.load_string(xml).ok() {
            return Self::default();
        }
        Self::from_document(&doc, "")
    }

    fn from_document(doc: &XmlDocument, xmlpath: &str) -> Self {
        let Some(games) = doc.child("roms") else {
            log::error!("Error parsing XML file \"{xmlpath}\" <roms> root is missing !");
            return Self::default();
        };

        let mut roms = Self::default();
        let is_true = |node: XmlNode<'_>, name: &str| {
            node.attribute(name).is_some_and(|a| a.value() == "true")
        };
        for game_node in games.children_named("rom") {
            let Some(id) = game_node.attribute("id") else {
                continue;
            };
            let name = id.value();

            if is_true(game_node, "device") {
                roms.push(name, "", ArcadeRomType::DEVICE);
                continue;
            }

            if is_true(game_node, "bios") {
                roms.push(name, "", ArcadeRomType::BIOS);
                continue;
            }

            let Some(display_name) = game_node.attribute("name") else {
                continue;
            };

            let mut flags = ArcadeRomType::NONE;
            if is_true(game_node, "vert") {
                flags |= ArcadeRomType::VERTICAL;
            }
            // Batocera reads the gun / wheel / trackball / spinner flags
            // from gamesdb.xml only (the attributes are commented out).

            roms.push(name, display_name.value(), flags);
        }

        roms.finish();
        roms
    }

    fn push(&mut self, id: &str, name: &str, flags: ArcadeRomType) {
        let (Ok(id_len), Ok(name_len), Ok(start)) = (
            u16::try_from(id.len()),
            u16::try_from(name.len()),
            u32::try_from(self.arena.len()),
        ) else {
            return;
        };
        self.arena.push_str(id);
        self.arena.push_str(name);
        self.entries.push(RomEntry {
            start,
            id_len,
            name_len,
            flags,
        });
    }

    /// Sorts by id; a set listed twice keeps its last entry (Batocera's
    /// `mArcadeRoms[name] = rom`).
    fn finish(&mut self) {
        let arena = &self.arena;
        self.entries
            .sort_by(|a, b| Self::id_in(arena, a).cmp(Self::id_in(arena, b)));
        self.entries.dedup_by(|later, earlier| {
            let same = Self::id_in(arena, later) == Self::id_in(arena, earlier);
            if same {
                *earlier = *later;
            }
            same
        });
        self.entries.shrink_to_fit();
        self.arena.shrink_to_fit();
    }

    fn id_in<'a>(arena: &'a str, e: &RomEntry) -> &'a str {
        let start = e.start as usize;
        &arena[start..start + e.id_len as usize]
    }

    fn find(&self, id: &str) -> Option<&RomEntry> {
        self.entries
            .binary_search_by(|e| Self::id_in(&self.arena, e).cmp(id))
            .ok()
            .map(|i| &self.entries[i])
    }

    /// The display name of a set (empty for a BIOS or device set), `None`
    /// for an unknown set.
    fn display_name(&self, id: &str) -> Option<&str> {
        self.find(id).map(|e| {
            let start = e.start as usize + e.id_len as usize;
            &self.arena[start..start + e.name_len as usize]
        })
    }

    /// The flags of a set (none for an unknown set).
    fn flags(&self, id: &str) -> ArcadeRomType {
        self.find(id).map_or(ArcadeRomType::NONE, |e| e.flags)
    }

    fn contains(&self, id: &str) -> bool {
        self.find(id).is_some()
    }

    /// The number of sets.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there is no set.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A game of `gamesdb.xml`: its id and input device flags.
type GameEntry = (Box<str>, ArcadeRomType);

/// An `arcade` game of `gamesdb.xml`: id, name, input device flags.
type ArcadeGame = (Box<str>, Box<str>, ArcadeRomType);

/// The games of `gamesdb.xml` (the rest of Batocera's `MameNames()`).
#[derive(Debug, Default)]
pub struct GamesDb {
    /// The `arcade` system's games (the part of `mArcadeRoms` read from
    /// gamesdb.xml), sorted by id.
    arcade: Vec<ArcadeGame>,
    /// `mNonArcadeGunGames`, `mNonArcadeWheelGames`,
    /// `mNonArcadeTrackballGames`, `mNonArcadeSpinnerGames`: per system
    /// name, the ids of the games with at least one input device.
    systems: HashMap<String, Vec<GameEntry>>,
}

impl GamesDb {
    /// Reads `gamesdb.xml`.
    fn load_file(xmlpath: &str) -> Self {
        let mut doc = XmlDocument::new();
        let result = doc.load_file(xmlpath);
        if !result.ok() {
            log::error!(
                "Error parsing XML file \"{xmlpath}\"!\n\t{}",
                result.description()
            );
            return Self::default();
        }
        Self::from_document(&doc, xmlpath)
    }

    /// Reads the text of a `gamesdb.xml`.
    #[cfg(test)]
    fn load_string(xml: &str) -> Self {
        let mut doc = XmlDocument::new();
        if !doc.load_string(xml).ok() {
            return Self::default();
        }
        Self::from_document(&doc, "")
    }

    fn from_document(doc: &XmlDocument, xmlpath: &str) -> Self {
        let Some(systems) = doc.child("systems") else {
            log::error!("Error parsing XML file \"{xmlpath}\" <systems> root is missing !");
            return Self::default();
        };
        log::info!("Parsing XML file \"{xmlpath}");

        let mut arcade: BTreeMap<Box<str>, (Box<str>, ArcadeRomType)> = BTreeMap::new();
        let mut non_arcade: HashMap<String, BTreeMap<Box<str>, ArcadeRomType>> = HashMap::new();

        for system_node in systems.children_named("system") {
            let Some(system_names) = system_node.attribute("id") else {
                continue;
            };

            // The games of the node: last name of an id, union of its
            // flags (Batocera's per-kind sets and `allGamesNames`).
            let mut all_games: BTreeMap<&str, (&str, ArcadeRomType)> = BTreeMap::new();
            for game_node in system_node.children_named("game") {
                let Some(game_id) = game_node.attribute("id") else {
                    continue;
                };
                let game_id = game_id.value();
                let game_name = game_node.attribute("name").map_or("", |a| a.value());
                if game_id.is_empty() || game_id == "default" {
                    continue;
                }

                let mut flags = ArcadeRomType::NONE;
                for (child, flag) in [
                    ("gun", ArcadeRomType::LIGHTGUN),
                    ("wheel", ArcadeRomType::WHEEL),
                    ("trackball", ArcadeRomType::TRACKBALL),
                    ("spinner", ArcadeRomType::SPINNER),
                ] {
                    if game_node.child(child).is_some() {
                        flags |= flag;
                    }
                }

                let entry = all_games.entry(game_id).or_insert((game_name, flags));
                entry.0 = game_name;
                entry.1 |= flags;
            }

            for system_name in system_names.value().split(',') {
                if system_name == "arcade" {
                    // Every game becomes an arcade set; a set already known
                    // keeps its name and gets the new flags.
                    for (&id, &(name, flags)) in &all_games {
                        arcade
                            .entry(id.into())
                            .and_modify(|e| e.1 |= flags)
                            .or_insert_with(|| (name.into(), flags));
                    }
                } else {
                    // Batocera replaces a system's list of a kind by the
                    // last <system> node having games of that kind; its
                    // checker forbids listing a system twice, so the lists
                    // of a repeated system are merged here.
                    let games = non_arcade.entry(trim(system_name).to_owned()).or_default();
                    for (&id, &(_, flags)) in &all_games {
                        if flags != ArcadeRomType::NONE {
                            *games.entry(id.into()).or_default() |= flags;
                        }
                    }
                }
            }
        }

        Self {
            arcade: arcade
                .into_iter()
                .map(|(id, (name, flags))| (id, name, flags))
                .collect(),
            systems: non_arcade
                .into_iter()
                .filter(|(_, games)| !games.is_empty())
                .map(|(system, games)| (system, games.into_iter().collect()))
                .collect(),
        }
    }

    fn find_arcade(&self, id: &str) -> Option<&ArcadeGame> {
        self.arcade
            .binary_search_by(|e| (*e.0).cmp(id))
            .ok()
            .map(|i| &self.arcade[i])
    }

    /// The name of an `arcade` game of gamesdb.xml.
    fn arcade_name(&self, id: &str) -> Option<&str> {
        self.find_arcade(id).map(|e| &*e.1)
    }

    /// The input device flags of a game of `system` (not `arcade`): those
    /// of every id its normalized name contains; `None` when the system
    /// has no such games.
    fn non_arcade_flags(&self, name: &str, system: &str) -> Option<ArcadeRomType> {
        let games = self.systems.get(system)?;
        let indexed_name = get_indexed_name(name);
        // Exact match or name contains: an id equal to the name is
        // contained in it.
        Some(
            games
                .iter()
                .filter(|(id, _)| indexed_name.contains(&**id))
                .fold(ArcadeRomType::NONE, |acc, (_, flags)| acc | *flags),
        )
    }
}

/// Batocera's `trim`: spaces, tabs and line breaks.
fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

/// The Batocera arcade sets, loaded on first use.
static ARCADE_ROMS: OnceLock<ArcadeRoms> = OnceLock::new();
/// The Batocera games database, loaded on first use.
static GAMES_DB: OnceLock<GamesDb> = OnceLock::new();

fn arcade_roms() -> &'static ArcadeRoms {
    ARCADE_ROMS.get_or_init(|| {
        let xmlpath = resource_manager::get_resource_path(":/arcaderoms.xml");
        if !file_system_util::exists(&xmlpath) {
            return ArcadeRoms::default();
        }
        ArcadeRoms::load_file(&xmlpath)
    })
}

fn games_db() -> &'static GamesDb {
    GAMES_DB.get_or_init(|| {
        let xmlpath = resource_manager::get_resource_path(":/gamesdb.xml");
        if !file_system_util::exists(&xmlpath) {
            return GamesDb::default();
        }
        GamesDb::load_file(&xmlpath)
    })
}

/// Batocera's `getIndexedName(name)`: the lower-cased letters and digits
/// of a file name, outside `(...)` and `[...]` tags (`"Duck Hunt (USA)"`
/// is `duckhunt`).
///
/// Batocera bug fixed: an operator precedence slip (`a && b && letter ||
/// digit`) kept the digits inside the tags (`"Duck Hunt (1985)"` was
/// `duckhunt1985`).
fn get_indexed_name(name: &str) -> String {
    let mut result = String::with_capacity(name.len());

    let mut inpar = false;
    let mut inblock = false;

    for c in name.bytes().map(|b| b.to_ascii_lowercase()) {
        if !inpar && !inblock && (c.is_ascii_lowercase() || c.is_ascii_digit()) {
            result.push(char::from(c));
        } else if c == b'(' {
            inpar = true;
        } else if c == b')' {
            inpar = false;
        } else if c == b'[' {
            inblock = true;
        } else if c == b']' {
            inblock = false;
        }
    }

    result
}

/// Batocera's `isVertical(name)`: a vertical arcade game.
pub fn is_vertical(name: &str) -> bool {
    arcade_roms().flags(name).contains(ArcadeRomType::VERTICAL)
}

/// The input device flags ([`ArcadeRomType::INPUTS`]) of a game: its file
/// stem `name`, the name of its system and whether the system is an arcade
/// one (Batocera's `isLightgun`, `isWheel`, `isTrackball` and `isSpinner`
/// at once).
///
/// An arcade set known to the arcade databases has the flags of its
/// `arcade` entry in gamesdb.xml; any other game (including arcade games
/// of other emulators, such as TeknoParrot or Triforce ones) has the flags
/// of the ids of its system in gamesdb.xml that its normalized name
/// ([`get_indexed_name`]) contains.
pub fn input_flags(name: &str, system_name: &str, is_arcade: bool) -> ArcadeRomType {
    let db = games_db();
    if is_arcade {
        if let Some(e) = db.find_arcade(name) {
            return e.2 & ArcadeRomType::INPUTS;
        }
        // arcaderoms.xml has no input flags: it is only read to know
        // whether the set is a known arcade set (no fallback then), and
        // only when the system has games of its own.
        if !db.systems.contains_key(system_name) || arcade_roms().contains(name) {
            return ArcadeRomType::NONE;
        }
        // if none is found : test on non normed names (aka triforce, teknoparrot)
    }

    db.non_arcade_flags(name, system_name)
        .unwrap_or(ArcadeRomType::NONE)
}

/// Batocera's `isLightgun(name, systemName, isArcade)`.
pub fn is_lightgun(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::LIGHTGUN)
}

/// Batocera's `isWheel(name, systemName, isArcade)`.
pub fn is_wheel(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::WHEEL)
}

/// Batocera's `isTrackball(name, systemName, isArcade)`.
pub fn is_trackball(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::TRACKBALL)
}

/// Batocera's `isSpinner(name, systemName, isArcade)`.
pub fn is_spinner(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::SPINNER)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> NameList {
        NameList::collect(|| names.iter().copied())
    }

    #[test]
    fn name_lists() {
        let l = list(&["a", "", "bc", "d"]);
        assert_eq!(l.len(), 4);
        assert_eq!(l.text, "abcd");
        assert_eq!(l.text.capacity(), 4);
        assert_eq!(l.ends.capacity(), 4);
        let names: Vec<&str> = (0..l.len()).map(|i| l.get(i)).collect();
        assert_eq!(names, ["a", "", "bc", "d"]);
        assert!(list(&[]).find("").is_none());
        // ES's binary search, `strcmp` order (bytes)
        let l = list(&["Z", "a", "b", "é"]);
        for (i, name) in ["Z", "a", "b", "é"].iter().enumerate() {
            assert_eq!(l.find(name), Some(i));
        }
        assert_eq!(l.find("c"), None);
        assert_eq!(list(&["", "a"]).find(""), Some(0));
    }

    /// The compact lists hold what ES's vectors of strings hold, in the
    /// same order: every pair, BIOS and device of the bundled files,
    /// compared with a plain reading of the parsed documents.
    #[test]
    fn name_lists_match_the_files() {
        let read = |file: &str, f: &dyn Fn(XmlNode<'_>) -> Vec<String>| {
            let mut doc = XmlDocument::new();
            let path = format!("{}/resources/{file}", env!("CARGO_MANIFEST_DIR"));
            assert!(doc.load_file(&path).ok());
            f(doc.root())
        };
        let names = |l: &NameList| {
            (0..l.len())
                .map(|i| l.get(i).to_owned())
                .collect::<Vec<_>>()
        };

        let _lock = crate::core::test_lock::lock();
        let m = MameNames::new();
        let games = |field: &'static str| {
            move |root: XmlNode<'_>| {
                root.children_named("game")
                    .map(|g| child_text(g, field).to_owned())
                    .collect()
            }
        };
        assert_eq!(
            names(&m.mame_names),
            read("mamenames.xml", &games("mamename"))
        );
        assert_eq!(
            names(&m.real_names),
            read("mamenames.xml", &games("realname"))
        );
        let texts = |tag: &'static str| {
            move |root: XmlNode<'_>| {
                root.children_named(tag)
                    .map(|n| n.text().get().to_owned())
                    .collect()
            }
        };
        assert_eq!(
            names(&m.mame_bioses),
            read("mamebioses.xml", &texts("bios"))
        );
        assert_eq!(
            names(&m.mame_devices),
            read("mamedevices.xml", &texts("device"))
        );
    }

    #[test]
    fn lookups_on_bundled_resources() {
        let _lock = crate::core::test_lock::lock();
        // `cargo test` runs in the repository root, which has resources/.
        let names = MameNames::new();
        assert!(names.mame_names.len() > 1000);
        assert_eq!(names.real_names.len(), names.mame_names.len());
        assert_eq!(names.get_real_name("005a"), "005 (earlier version?)");
        assert_eq!(names.get_real_name("not_a_mame_game"), "not_a_mame_game");
        assert!(names.is_bios("neogeo"));
        assert!(!names.is_bios("005"));
        assert!(names.is_device("24c01"));
        assert!(!names.is_device("neogeo"));
    }

    #[test]
    fn global_functions() {
        let _lock = crate::core::test_lock::lock();
        init();
        assert!(is_bios("3dobios"));
        assert_eq!(get_real_name("005"), "005");
        deinit();
        // getInstance recreates the instance on demand.
        assert!(is_device("22vp931"));
    }

    #[test]
    fn binary_search_requires_sorted_entries() {
        let names = MameNames {
            mame_names: list(&["a", "c", "b"]),
            real_names: list(&["A", "C", "B"]),
            ..MameNames::default()
        };
        assert_eq!(names.get_real_name("a"), "A");
        assert_eq!(names.get_real_name("c"), "C");
        // ES quirk: "b" is out of order and is not found.
        assert_eq!(names.get_real_name("b"), "b");
        // but ES's files list it: the Batocera databases do not answer
        let mut names = names;
        assert!(names.knows("b"));
        assert!(names.knows("c"));
        assert!(!names.knows("d"));
        assert!(list(&["a", "b"]).find("b").is_some());
        assert!(list(&[]).find("b").is_none());
    }

    // Batocera databases ---------------------------------------------------

    const ROMS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<roms>
  <rom id="005" vert="true" name="005" />
  <rom id="dev1" device="true" name="ignored" />
  <rom id="bios1" bios="true" />
  <rom id="b" name="B" vert="false" />
  <rom id="a" name="A (old)" />
  <rom id="a" name="A (new)" vert="true" />
  <rom id="noname" />
  <rom name="no id" />
  <rom id="zz" bios="false" device="no" name="ZZ" />
</roms>"#;

    const GAMESDB: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<systems>
  <system id="arcade">
    <game id="g1" name="Gun 1"><gun/></game>
    <game id="w1"><wheel rotation="270"/></game>
    <game id="w1" name="Wheel 1"><spinner/></game>
    <game id="plain" name="Plain"></game>
    <game id="default"><gun/></game>
    <game id=""><gun/></game>
  </system>
  <system id="nes">
    <game id="duckhunt"><gun/></game>
    <game id="arkanoid"><spinner type="arkanoid"/></game>
    <game id="arkanoidii"><spinner type="arkanoid"/></game>
    <game id="nothing"><controller/></game>
    <game id="default"><gun/></game>
  </system>
  <system id="psx, ps2"><game id="gcon"><gun/><trackball/></game></system>
  <system id="empty"><game id="x"><video/></game></system>
  <system><game id="y"><gun/></game></system>
</systems>"#;

    #[test]
    fn arcade_roms_file() {
        let roms = ArcadeRoms::load_string(ROMS);
        assert_eq!(roms.len(), 6);
        assert_eq!(roms.display_name("005"), Some("005"));
        assert_eq!(roms.flags("005"), ArcadeRomType::VERTICAL);
        // devices and BIOS sets: flags, no name
        assert_eq!(roms.display_name("dev1"), Some(""));
        assert_eq!(roms.flags("dev1"), ArcadeRomType::DEVICE);
        assert_eq!(roms.flags("bios1"), ArcadeRomType::BIOS);
        assert_eq!(roms.flags("b"), ArcadeRomType::NONE);
        // the last entry of a set wins
        assert_eq!(roms.display_name("a"), Some("A (new)"));
        assert_eq!(roms.flags("a"), ArcadeRomType::VERTICAL);
        // a game without name or id is skipped
        assert!(!roms.contains("noname"));
        assert_eq!(roms.display_name("zz"), Some("ZZ"));
        assert_eq!(roms.display_name("nope"), None);
        assert_eq!(roms.flags("nope"), ArcadeRomType::NONE);
        assert!(ArcadeRoms::load_string("<nope/>").is_empty());
        assert!(ArcadeRoms::load_file("/nonexistent/arcaderoms.xml").is_empty());
    }

    #[test]
    fn games_db_file() {
        let db = GamesDb::load_string(GAMESDB);
        // arcade games: union of the flags, last name of the node
        let g1 = db.find_arcade("g1").unwrap();
        assert_eq!((&*g1.1, g1.2), ("Gun 1", ArcadeRomType::LIGHTGUN));
        let w1 = db.find_arcade("w1").unwrap();
        assert_eq!(
            (&*w1.1, w1.2),
            ("Wheel 1", ArcadeRomType::WHEEL | ArcadeRomType::SPINNER)
        );
        assert_eq!(db.arcade_name("plain"), Some("Plain"));
        assert!(db.find_arcade("default").is_none());
        assert!(db.find_arcade("").is_none());

        // other systems: substring matches on the indexed name
        let flags = |name: &str, system: &str| db.non_arcade_flags(name, system);
        assert_eq!(
            flags("Duck Hunt (World).nes", "nes"),
            Some(ArcadeRomType::LIGHTGUN)
        );
        assert_eq!(
            flags("Arkanoid II (Japan)", "nes"),
            Some(ArcadeRomType::SPINNER)
        );
        assert_eq!(
            flags("Duck Hunt + Arkanoid", "nes"),
            Some(ArcadeRomType::LIGHTGUN | ArcadeRomType::SPINNER)
        );
        assert_eq!(flags("Nothing", "nes"), Some(ArcadeRomType::NONE));
        assert_eq!(flags("Mario", "nes"), Some(ArcadeRomType::NONE));
        assert_eq!(flags("Duck Hunt", "snes"), None);
        // a list of system ids, trimmed
        assert_eq!(
            flags("GCon", "ps2"),
            Some(ArcadeRomType::LIGHTGUN | ArcadeRomType::TRACKBALL)
        );
        assert!(flags("GCon", "psx").is_some());
        // a system without input device games has no table
        assert_eq!(flags("x", "empty"), None);
        assert!(GamesDb::load_string("<nope/>").systems.is_empty());
    }

    #[test]
    fn indexed_names() {
        assert_eq!(get_indexed_name("Duck Hunt (USA)"), "duckhunt");
        assert_eq!(get_indexed_name("Duck Hunt (1985) [!]"), "duckhunt");
        assert_eq!(
            get_indexed_name("3-in-1 Super Gun [b1] (Unl)"),
            "3in1supergun"
        );
        assert_eq!(get_indexed_name("Café 2"), "caf2");
        assert_eq!(get_indexed_name(""), "");
        // unbalanced tags
        assert_eq!(get_indexed_name("a)b(c]d[e"), "ab");
    }

    #[test]
    fn bundled_batocera_files() {
        let roms = ArcadeRoms::load_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/arcaderoms.xml"
        ));
        assert_eq!(roms.len(), 52968);
        assert!(roms.flags("1941").contains(ArcadeRomType::VERTICAL));
        assert_eq!(
            roms.display_name("10yard"),
            Some("10-Yard Fight (World, set 1)")
        );
        assert_eq!(roms.flags("atluspsx"), ArcadeRomType::BIOS);
        // device and BIOS: the device flag only, like Batocera
        assert_eq!(roms.flags("alpha8301"), ArcadeRomType::DEVICE);
        assert_eq!(roms.flags("09825_67907"), ArcadeRomType::DEVICE);

        let db = GamesDb::load_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/gamesdb.xml"
        ));
        assert!(
            db.find_arcade("18wheelr")
                .unwrap()
                .2
                .contains(ArcadeRomType::WHEEL)
        );
        assert!(
            db.find_arcade("2spicy")
                .unwrap()
                .2
                .contains(ArcadeRomType::LIGHTGUN)
        );
        assert_eq!(db.arcade_name("2Spicy"), Some("2 Spicy"));
        assert_eq!(
            db.non_arcade_flags("Duck Hunt (World)", "nes"),
            Some(ArcadeRomType::LIGHTGUN)
        );
        assert_eq!(
            db.non_arcade_flags("F-Zero AX (Rev E)", "triforce"),
            Some(ArcadeRomType::WHEEL)
        );
        let ids: usize = db.systems.values().map(Vec::len).sum();
        assert!(ids > 1000, "{ids}");
    }

    #[test]
    fn merged_lookups() {
        let _lock = crate::core::test_lock::lock();
        init();
        // known to ES: ES's answers
        assert_eq!(get_real_name("005a"), "005 (earlier version?)");
        assert!(is_bios("neogeo"));
        assert!(is_device("24c01"));
        // listed out of order in mamedevices.xml: ES does not find it, and
        // neither does the merged lookup (arcaderoms.xml has it)
        assert!(!is_device("tms5220"));
        // unknown to ES: Batocera's
        assert_eq!(get_real_name("100doors"), "100 doors");
        assert_eq!(
            get_real_name("abclisdx"),
            "After Burner Climax (SDX) (Rev A)"
        );
        assert_eq!(get_real_name("atluspsx"), "atluspsx");
        assert!(is_bios("atluspsx"));
        assert!(!is_device("atluspsx"));
        assert!(is_device("09825_67907"));
        assert!(is_bios_or_device("09825_67907"));
        assert!(!is_bios_or_device("100doors"));
        // unknown to both
        for name in ["", "unknown", "SF2", " sf2", "sf2 "] {
            assert_eq!(get_real_name(name), name);
            assert!(!is_bios(name));
            assert!(!is_device(name));
        }

        assert!(is_vertical("1941"));
        assert!(!is_vertical("10yard"));

        // arcade sets: exact, no fallback for known sets
        assert!(is_wheel("18wheelr", "arcade", true));
        assert!(is_lightgun("2spicy", "mame", true));
        assert!(!is_lightgun("10yard", "arcade", true));
        assert!(is_lightgun("duckhunt", "arcade", true)); // VS. Duck Hunt
        assert!(!is_lightgun("Duck Hunt (World)", "arcade", true));
        // other systems: name contains an id
        assert!(is_lightgun("Duck Hunt (World).nes", "nes", false));
        assert!(!is_lightgun("Duck Hunt (World).nes", "snes", false));
        assert!(is_spinner("Arkanoid (USA)", "nes", false));
        assert!(!is_trackball("Arkanoid (USA)", "nes", false));
        // an arcade system with games of its own (Triforce)
        assert!(is_wheel("F-Zero AX", "triforce", true));
        assert_eq!(
            input_flags("Duck Hunt", "nes", false),
            ArcadeRomType::LIGHTGUN
        );
    }
}
