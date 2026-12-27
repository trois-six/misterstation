//! Port of `es-core/src/MameNames.{h,cpp}`: MAME short names to real game
//! names (`resources/mamenames.xml`), and the BIOS / device sets hidden from
//! gamelists (`mamebioses.xml`, `mamedevices.xml`).
//!
//! ES's `MameNames*` singleton becomes a process-wide instance behind
//! [`init`], [`deinit`] and the lookup functions. ES creates it at
//! start-up; here the first lookup does (an arcade or Neo Geo game, while
//! its system loads), so ES's three files are not read without such a
//! system (see [`init`]).
//!
//! # Additions (Batocera)
//!
//! Batocera's `MameNames` (re-implemented from its behavior) replaces ES's
//! three files with two of its own (MIT, see `LICENSES/batocera-data.txt`):
//!
//! * `resources/arcaderoms.xml` (4.6 MB, 61k sets): display names, BIOS
//!   and device sets, vertical games;
//! * `resources/gamesdb.xml` (213 KB): light-gun, wheel, trackball and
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
//! 12-byte records (0.6 MB): 2.8 MB resident, read by a flat scan of the
//! file (no XML document at the peak; pugixml only for a file of another
//! shape); Batocera keeps ~8 MB of hash map. A lookup is a binary search.
//! A name no id of the bundled files can be (a MiSTer `.mra` stem, with
//! spaces or parentheses) reads neither ES's files nor `arcaderoms.xml`
//! (see [`may_be_es_id`]). A name of an id's shape that no bundled file
//! lists (MiSTer's `_Arcade/cores` and `_alternatives` folders) reads none
//! of the five files either, nor a name no file lists as a BIOS or device
//! set the three files of the candidates: filters of their names made at
//! build time answer first ([`known_ids`]). The input flags of a non-arcade game
//! cost one scan of its system's ids (a few microseconds); callers cache
//! them per game.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use crate::core::log as es_log;
use crate::core::resources::resource_manager;
use crate::core::test_lock;
use crate::core::utils::file_system_util;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};

mod known_ids;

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
///
/// MiSTerStation: not called at start-up (ES calls it before loading the
/// systems); the lookups create the instance on first use (see [`with`]),
/// so a setup without arcade or Neo Geo systems never reads ES's files.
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
    // (the systems loaded in parallel log its reading as if loaded one
    // after the other, see `core::log::shared_ref`)
    es_log::shared_ref(INSTANCE_LOG);
    let mut instance = instance();
    f(instance.get_or_insert_with(|| es_log::shared_init(INSTANCE_LOG, MameNames::new)))
}

/// The key of the instance's reading in the log (see `core::log::shared_ref`).
const INSTANCE_LOG: &str = "mame_names"; // getInstance

/// `MameNames::getInstance()->getRealName(name)`: ES's real name of a set
/// ES's files know, otherwise Batocera's display name (the name itself
/// when neither knows it, or for a BIOS / device set).
pub fn get_real_name(mame_name: &str) -> String {
    // listed nowhere: every lookup below answers with the name itself
    if !known_ids::may_be_listed(mame_name) {
        return mame_name.to_owned();
    }
    if may_be_es_id(mame_name)
        && let Some(name) = with(|m| m.knows(mame_name).then(|| m.get_real_name(mame_name)))
    {
        return name;
    }
    let display_name = if may_be_rom_id(mame_name) {
        arcade_roms().display_name(mame_name)
    } else {
        None
    };
    match display_name {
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
    if !known_ids::may_be_asset(bios_name) {
        return false;
    }
    may_be_es_id(bios_name)
        .then(|| with(|m| m.knows(bios_name).then(|| m.is_bios(bios_name))))
        .flatten()
        .unwrap_or_else(|| rom_flags(bios_name).contains(ArcadeRomType::BIOS))
}

/// `MameNames::getInstance()->isDevice(name)`: ES's answer for a set ES's
/// files know, otherwise Batocera's device flag.
pub fn is_device(device_name: &str) -> bool {
    if !known_ids::may_be_asset(device_name) {
        return false;
    }
    may_be_es_id(device_name)
        .then(|| with(|m| m.knows(device_name).then(|| m.is_device(device_name))))
        .flatten()
        .unwrap_or_else(|| rom_flags(device_name).contains(ArcadeRomType::DEVICE))
}

/// The flags `arcaderoms.xml` gives `name` (none for a set it does not
/// list), read only when it may list it ([`may_be_rom_id`]).
fn rom_flags(name: &str) -> ArcadeRomType {
    if may_be_rom_id(name) {
        arcade_roms().flags(name)
    } else {
        ArcadeRomType::NONE
    }
}

// Names no set can have ---------------------------------------------------------

/// The bytes the ids of a database use: ASCII letters (`upper`: capitals
/// too), digits, `_` and the bytes of `extra`.
const fn id_bytes(upper: bool, extra: &[u8]) -> [bool; 256] {
    let mut t = [false; 256];
    let mut c = 0;
    while c < 128 {
        t[c] = matches!(c, 0x61..=0x7A | 0x30..=0x39 | 0x5F) || (upper && matches!(c, 0x41..=0x5A));
        c += 1;
    }
    let mut i = 0;
    while i < extra.len() {
        t[extra[i] as usize] = true;
        i += 1;
    }
    t
}

/// The shape of the ids of the bundled copies of some resource files: the
/// bytes they use and the longest one. A name of another shape is in none
/// of these files.
struct IdShape {
    /// The files (resource paths) and the sizes of their bundled copies.
    files: &'static [(&'static str, u64)],
    bytes: [bool; 256],
    max_len: usize,
}

/// ES's files (MAME short names: `[a-z0-9_]`).
static ES_IDS: IdShape = IdShape {
    files: &[
        (":/mamenames.xml", 4_133_659),
        (":/mamebioses.xml", 1_989),
        (":/mamedevices.xml", 110_784),
    ],
    bytes: id_bytes(false, b""),
    max_len: 30,
};

/// `arcaderoms.xml` (MAME, FBNeo and device ids: a few with capitals or
/// `-`).
static ROM_IDS: IdShape = IdShape {
    files: &[(":/arcaderoms.xml", 4_623_488)],
    bytes: id_bytes(true, b"-"),
    max_len: 32,
};

impl IdShape {
    /// Whether the files are the bundled copies (by their size): only then
    /// is the shape known. One `stat` per file, once.
    fn applies(&self) -> bool {
        self.files.iter().all(|&(resource, size)| {
            std::fs::metadata(resource_manager::get_resource_path(resource))
                .is_ok_and(|m| m.len() == size)
        })
    }

    /// Whether `name` has the shape of an id.
    fn fits(&self, name: &str) -> bool {
        name.len() <= self.max_len && name.bytes().all(|c| self.bytes[usize::from(c)])
    }
}

/// Whether ES's files ([`ES_IDS`]) are the bundled copies.
static ES_IDS_APPLY: OnceLock<bool> = OnceLock::new();
/// Whether `arcaderoms.xml` ([`ROM_IDS`]) is the bundled copy.
static ROM_IDS_APPLY: OnceLock<bool> = OnceLock::new();

/// Not in ES nor Batocera (performance): false when ES's files certainly
/// do not list `name`, without reading them.
///
/// MiSTer's `arcade` system names its `.mra` files through MAME names, and
/// most installations have no gamelist for it: every file is looked up.
/// MRA stems (`Pac-Man (Midway)`, `1942 (Revision B)`) have spaces,
/// parentheses or capitals, which no MAME id has, so the lookups would
/// read and parse ES's three files (4.2 MB) and `arcaderoms.xml` (4.6 MB)
/// at every start for no match. A name outside the bundled files' id
/// shape (pinned by a test) answers as an unknown set does. A changed copy
/// of a file (another size) is always read.
fn may_be_es_id(name: &str) -> bool {
    !*ES_IDS_APPLY.get_or_init(|| ES_IDS.applies()) || ES_IDS.fits(name)
}

/// [`may_be_es_id`] for `arcaderoms.xml`.
fn may_be_rom_id(name: &str) -> bool {
    !*ROM_IDS_APPLY.get_or_init(|| ROM_IDS.applies()) || ROM_IDS.fits(name)
}

/// Batocera's `isBiosOrDevice(name)`: a set hidden from arcade gamelists.
#[cfg(test)]
pub fn is_bios_or_device(name: &str) -> bool {
    is_bios(name) || is_device(name)
}

/// Not in ES (performance): false when `name` is certainly neither a BIOS
/// nor a device set ([`is_bios_or_device`] is false), without the name
/// tables; true when it may be one (the caller asks [`is_bios`] and
/// [`is_device`]).
///
/// The folder scan asks for every file of an arcade or Neo Geo system.
/// [`is_bios`] and [`is_device`] need `mamenames.xml` (4.1 MB) and
/// `arcaderoms.xml` (3.6 MB), parsed into 4.7 MB of tables, although
/// nearly no file is such a set and the gamelists name the games. A set
/// is one only if a file lists it: `mamebioses.xml`, `mamedevices.xml`,
/// or `arcaderoms.xml` with `bios` or `device` set. Those names (about
/// 11,000, 150 KB) are read once without logging ([`AssetCandidates`]);
/// a name outside them is no such set whatever the files hold. When the
/// files cannot be read that way, every name may be one (the tables
/// answer). A name the bundled files list as no BIOS or device set
/// ([`known_ids`]) is none without the candidates: MiSTer's `arcade` system
/// (744 `.mra` files on the board, some of an id's shape such as `ASO` or
/// `megaforcu`) does not read the three files (3.7 MB) at every start for
/// them.
pub fn may_be_bios_or_device(name: &str) -> bool {
    known_ids::may_be_asset(name) && {
        es_log::shared_ref("mame_names::asset_candidates");
        ASSET_CANDIDATES.get_or_init(|| {
            es_log::shared_init("mame_names::asset_candidates", AssetCandidates::load)
        })
    }
    .as_ref()
    .is_none_or(|candidates| candidates.0.find(name).is_some())
}

/// The names [`may_be_bios_or_device`] answers true for, sorted; `None`
/// when they could not be read.
struct AssetCandidates(NameList);

static ASSET_CANDIDATES: OnceLock<Option<AssetCandidates>> = OnceLock::new();

impl AssetCandidates {
    fn load() -> Option<Self> {
        let read = |resource: &str| -> Option<Vec<u8>> {
            let xmlpath = resource_manager::get_resource_path(resource);
            if !file_system_util::exists(&xmlpath) {
                return Some(Vec::new());
            }
            std::fs::read(&xmlpath).ok()
        };
        let bioses = read(":/mamebioses.xml")?;
        let devices = read(":/mamedevices.xml")?;
        let roms = read(":/arcaderoms.xml")?;
        let (bioses, devices) = (
            flat_names(&bioses, "bios")?,
            flat_names(&devices, "device")?,
        );
        let roms = if roms.is_empty() {
            Vec::new()
        } else {
            arcade_asset_ids(&roms)?
        };
        let mut names: Vec<&str> = (0..bioses.len())
            .map(|i| bioses.get(i))
            .chain((0..devices.len()).map(|i| devices.get(i)))
            .chain(roms)
            .collect();
        names.sort_unstable();
        names.dedup();
        let bytes = names.iter().map(|n| n.len()).sum();
        let mut list = NameList::with_capacity(names.len(), bytes);
        for name in names {
            list.push(name);
        }
        Some(Self(list))
    }
}

/// The names of one of ES's lists (`tag` elements' text) read by
/// [`read_flat_list`]; empty for an empty file (a missing one); `None`
/// when it is not of that shape.
fn flat_names(bytes: &[u8], tag: &str) -> Option<NameList> {
    if bytes.is_empty() {
        return Some(NameList::default());
    }
    read_flat_list(bytes, tag, &[])?.into_iter().next()
}

/// The `id` of every `<rom>` element of `arcaderoms.xml` with a `bios` or
/// `device` attribute set to `true` (and maybe of a few more: more names
/// is only slower). `None` for text this reader cannot be sure about: a
/// NUL (UTF-16), an element whose attributes it cannot read, an `id`,
/// `bios` or `device` value pugixml would change (references, line
/// breaks, tabs), or a `<` it cannot place.
///
/// Only the elements around an occurrence of `bios` or `device` are read:
/// an element with such an attribute holds that text, and its tag starts
/// at the last `<` before it (a `<` inside an attribute value, which this
/// reader cannot place, is refused). An occurrence in a comment, or after
/// another tag's `<` with no quote in between (outside any attribute),
/// belongs to no `<rom>` element's attributes.
fn arcade_asset_ids(bytes: &[u8]) -> Option<Vec<&str>> {
    if bytes.contains(&0) {
        return None;
    }
    let mut starts = Vec::new();
    for word in [&b"bios"[..], &b"device"[..]] {
        let mut from = 0;
        while let Some(at) = find_bytes(&bytes[from..], word) {
            let at = from + at;
            from = at + word.len();
            let lt = bytes[..at].iter().rposition(|&c| c == b'<')?;
            let tag = &bytes[lt..at];
            if tag.starts_with(b"<rom")
                && tag
                    .get(4)
                    .is_some_and(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
            {
                starts.push(lt);
            } else if tag.starts_with(b"<!--") {
                // inside the comment, or after its end with no other `<`
                // (text, outside any attribute)
            } else if tag.contains(&b'"') || tag.contains(&b'\'') {
                return None;
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();

    let is_space = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r');
    let mut ids = Vec::new();
    for start in starts {
        let b = &bytes[start..];
        let mut i = 4;
        let (mut id, mut asset) = (None, false);
        loop {
            while b.get(i).is_some_and(|&c| is_space(c)) {
                i += 1;
            }
            match *b.get(i)? {
                b'/' | b'>' => break,
                _ => {}
            }
            // name = "value" (or 'value')
            let name_start = i;
            while b
                .get(i)
                .is_some_and(|&c| !is_space(c) && !matches!(c, b'=' | b'/' | b'>'))
            {
                i += 1;
            }
            let name = &b[name_start..i];
            while b.get(i).is_some_and(|&c| is_space(c)) {
                i += 1;
            }
            // (a `<` read as part of an attribute: not an element this
            // reader understands)
            if name.is_empty() || name.contains(&b'<') || *b.get(i)? != b'=' {
                return None;
            }
            i += 1;
            while b.get(i).is_some_and(|&c| is_space(c)) {
                i += 1;
            }
            let quote = *b.get(i)?;
            if quote != b'"' && quote != b'\'' {
                return None;
            }
            let value_start = i + 1;
            let len = b[value_start..].iter().position(|&c| c == quote)?;
            let value = &b[value_start..value_start + len];
            i = value_start + len + 1;
            if value.contains(&b'<') {
                return None;
            }
            if matches!(name, b"id" | b"bios" | b"device") {
                if value
                    .iter()
                    .any(|c| matches!(c, b'&' | b'\t' | b'\n' | b'\r'))
                {
                    return None;
                }
                match name {
                    b"id" => {
                        if id.is_none() {
                            id = Some(std::str::from_utf8(value).ok()?);
                        }
                    }
                    _ => asset |= value == b"true",
                }
            }
        }
        if asset && let Some(id) = id {
            ids.push(id);
        }
    }
    Some(ids)
}

/// The first position of `needle` (a few bytes) in `haystack`:
/// Horspool's search, which mostly skips `needle.len()` bytes per step
/// (`std` has no `memmem`).
fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let n = needle.len();
    let mut skip = [n; 256];
    for (i, &c) in needle[..n - 1].iter().enumerate() {
        skip[usize::from(c)] = n - 1 - i;
    }
    let mut at = 0;
    while at + n <= haystack.len() {
        let last = haystack[at + n - 1];
        if last == needle[n - 1] && haystack[at..at + n - 1] == needle[..n - 1] {
            return Some(at);
        }
        at += skip[usize::from(last)];
    }
    None
}

/// Parses `xmlpath` (`doc.load_file`) and reads ES's names from it (see
/// [`dom_names`]); `None` (after logging like ES) when the file is
/// unreadable or invalid.
///
/// The file is first read by [`read_flat_list`], which takes the names of
/// a well-formed file of the shape ES's files have without building a
/// document (a tenth of the instructions, no tree in memory: 4 MB instead
/// of 13 MB at the peak for `mamenames.xml`); any other content is parsed
/// by the pugixml port. The two give the same names: see the tests.
fn read_names(xmlpath: &str, tag: &str, fields: &[&str]) -> Option<Vec<NameList>> {
    log::info!("Parsing XML file \"{xmlpath}\"...");

    let bytes = std::fs::read(xmlpath).ok();
    if let Some(lists) = bytes
        .as_deref()
        .and_then(|bytes| read_flat_list(bytes, tag, fields))
    {
        return Some(lists);
    }

    let mut doc = XmlDocument::new();
    // the bytes read: the same parse as `load_file`'s, without reading
    // the file again
    let result = match &bytes {
        Some(bytes) => doc.load_buffer(bytes),
        None => doc.load_file(xmlpath),
    };

    if !result.ok() {
        log::error!(
            "Error parsing XML file \"{xmlpath}\"!\n\t{}",
            result.description()
        );
        return None;
    }

    Some(dom_names(doc.root(), tag, fields))
}

/// ES's loops over a parsed MAME file: the top-level `tag` elements, and
/// of each, `text().get()` (no `fields`), or `child(field).text().get()`
/// for each field (one list per field).
fn dom_names(root: XmlNode<'_>, tag: &str, fields: &[&str]) -> Vec<NameList> {
    if fields.is_empty() {
        return vec![NameList::collect(|| {
            root.children_named(tag).map(|node| node.text().get())
        })];
    }
    fields
        .iter()
        .map(|field| {
            NameList::collect(|| root.children_named(tag).map(|node| child_text(node, field)))
        })
        .collect()
}

/// `node.child(name).text().get()`.
fn child_text<'a>(node: XmlNode<'a>, name: &str) -> &'a str {
    node.child(name).map_or("", |n| n.text().get())
}

/// The classes of [`BYTE_CLASS`].
const TEXT: u8 = 0;
const SPACE: u8 = 1;
const LT: u8 = 2;
const AMP: u8 = 3;
const REJECT: u8 = 4;

/// What a byte is in the text [`read_flat_list`] reads: `<`, `&`, a
/// whitespace pugixml drops (space, tab, LF), a byte it does not read
/// (CR: pugixml converts line ends), or text.
static BYTE_CLASS: [u8; 256] = {
    let mut t = [TEXT; 256];
    t[b' ' as usize] = SPACE;
    t[b'\t' as usize] = SPACE;
    t[b'\n' as usize] = SPACE;
    t[b'<' as usize] = LT;
    t[b'&' as usize] = AMP;
    t[b'\r' as usize] = REJECT;
    t
};

/// [`NAME_CHARS`]: a character a tag name can start with.
const NAME_START: u8 = 2;

/// The ASCII characters of a tag name [`read_flat_list`] reads:
/// [`NAME_START`] for those a name can start with (letters, `_`, `:`), 1
/// for the others (digits, `-`, `.`), 0 for the rest.
static NAME_CHARS: [u8; 256] = {
    let mut t = [0; 256];
    let mut c = 0;
    while c < 128 {
        let b = c as u8;
        t[c] = if b.is_ascii_alphabetic() || b == b'_' || b == b':' {
            NAME_START
        } else if b.is_ascii_digit() || b == b'-' || b == b'.' {
            1
        } else {
            0
        };
        c += 1;
    }
    t
};

/// [`dom_names`] read straight from the bytes of a file, for the files
/// that are, like ES's: valid UTF-8 without BOM, comments and elements at
/// the top level, elements without attributes holding text and, one
/// level down, elements holding only text; text with the five named
/// references only, no carriage return. `None` for anything else (the
/// caller parses the file with pugixml).
///
/// What pugixml (`parse_default`) gives for such a file: comments and
/// whitespace-only text dropped, other text kept as it is (not trimmed),
/// references decoded; `text().get()` is an element's first text.
fn read_flat_list(bytes: &[u8], tag: &str, fields: &[&str]) -> Option<Vec<NameList>> {
    // a NUL ends pugixml's buffer early (an error, or less content)
    if bytes.starts_with(b"\xef\xbb\xbf") || bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let b = text.as_bytes();
    let mut lists = vec![NameList::default(); fields.len().max(1)];
    // the values of the element being read: its own text, then each field
    let mut values: Vec<Option<Range<usize>>> = vec![None; fields.len() + 1];
    // decoded text (with references): kept here, `values` index it past
    // `b.len()`
    let mut decoded = String::new();
    let mut elements = 0;
    let mut i = 0;

    // A tag name at `i` (ASCII name characters, pugixml's start rules),
    // followed by `>`: the name and the position after `>`.
    let name_at = |i: usize| -> Option<(&str, usize)> {
        if b.get(i)
            .is_none_or(|&c| NAME_CHARS[usize::from(c)] != NAME_START)
        {
            return None;
        }
        let len = b[i..]
            .iter()
            .position(|&c| NAME_CHARS[usize::from(c)] == 0)?;
        (b[i + len] == b'>').then(|| (&text[i..i + len], i + len + 1))
    };
    // `</name>` at `i`: the position after it.
    let close_at = |i: usize, name: &str| -> Option<usize> {
        let end = i + 2 + name.len();
        (b.get(i..=end)?.starts_with(b"</") && &b[i + 2..end] == name.as_bytes() && b[end] == b'>')
            .then_some(end + 1)
    };
    // The text from `i` to the next `<`: `None` for a reference other than
    // the five named ones, a carriage return or a NUL (and at the end of
    // the file); otherwise its range (in `decoded` past `b.len()` when it
    // has references), `None` inside when it is whitespace only, and the
    // position of the `<`.
    let text_at = |i: usize, decoded: &mut String| -> Option<(Option<Range<usize>>, usize)> {
        // one pass: where the run ends, and what it holds
        let (mut ws_only, mut references) = (true, false);
        let mut end = i;
        loop {
            match BYTE_CLASS[usize::from(*b.get(end)?)] {
                TEXT => ws_only = false,
                SPACE => {}
                LT => break,
                AMP => (ws_only, references) = (false, true),
                _ => return None,
            }
            end += 1;
        }
        if ws_only {
            return Some((None, end));
        }
        if !references {
            return Some((Some(i..end), end));
        }
        let start = decoded.len();
        let mut rest = &text[i..end];
        while let Some(amp) = rest.find('&') {
            decoded.push_str(&rest[..amp]);
            rest = &rest[amp..];
            let (c, len) = [
                ("&amp;", '&'),
                ("&lt;", '<'),
                ("&gt;", '>'),
                ("&quot;", '"'),
                ("&apos;", '\''),
            ]
            .iter()
            .find(|(entity, _)| rest.starts_with(entity))
            .map(|(entity, c)| (*c, entity.len()))?;
            decoded.push(c);
            rest = &rest[len..];
        }
        decoded.push_str(rest);
        Some((Some(b.len() + start..b.len() + decoded.len()), end))
    };

    loop {
        // top level: whitespace, comments, elements
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n') {
            i += 1;
        }
        if i == b.len() {
            break;
        }
        if b[i..].starts_with(b"<!--") {
            i += 4 + text[i + 4..].find("-->")? + 3;
            continue;
        }
        if b[i] != b'<' {
            return None;
        }
        let (name, after) = name_at(i + 1)?;
        i = after;
        elements += 1;
        let wanted = name == tag;
        values.iter_mut().for_each(|v| *v = None);

        // the element's content: text and child elements holding text
        loop {
            let (run, end) = text_at(i, &mut decoded)?;
            if values[0].is_none() {
                values[0] = run;
            }
            i = end;
            if b.get(i + 1) == Some(&b'/') {
                i = close_at(i, name)?;
                break;
            }
            let (child, after) = name_at(i + 1)?;
            let (run, end) = text_at(after, &mut decoded)?;
            i = close_at(end, child)?;
            // `child(field)`: the first child of that name
            if let Some(f) = fields.iter().position(|f| *f == child) {
                let seen = &mut values[f + 1];
                if seen.is_none() {
                    // an empty first child gives "", not a later one's text
                    *seen = Some(run.unwrap_or(0..0));
                }
            }
        }

        if wanted {
            let get = |v: &Option<Range<usize>>| match v {
                Some(r) if r.start >= b.len() => &decoded[r.start - b.len()..r.end - b.len()],
                Some(r) => &text[r.clone()],
                None => "",
            };
            if fields.is_empty() {
                lists[0].push(get(&values[0]));
            } else {
                for (list, value) in lists.iter_mut().zip(&values[1..]) {
                    list.push(get(value));
                }
            }
        }
        decoded.clear();
    }

    // pugixml: "No document element found"
    if elements == 0 {
        return None;
    }
    for list in &mut lists {
        list.text.shrink_to_fit();
        list.ends.shrink_to_fit();
    }
    Some(lists)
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

        // `<game>`: `NamePair { mamename, realname }`
        let Some(pairs) = read_names(&xmlpath, "game", &["mamename", "realname"]) else {
            return names;
        };
        let [mame_names, real_names] = <[NameList; 2]>::try_from(pairs).ok().unwrap_or_default();
        names.mame_names = mame_names;
        names.real_names = real_names;

        // Read bios
        let xmlpath = resource_manager::get_resource_path(":/mamebioses.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(bioses) = read_names(&xmlpath, "bios", &[]) else {
            return names;
        };
        names.mame_bioses = bioses.into_iter().next().unwrap_or_default();

        // Read devices
        let xmlpath = resource_manager::get_resource_path(":/mamedevices.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(devices) = read_names(&xmlpath, "device", &[]) else {
            return names;
        };
        names.mame_devices = devices.into_iter().next().unwrap_or_default();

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
    ///
    /// The file is first read by [`ArcadeRoms::read_flat`], which takes the
    /// sets of a file of the bundled one's shape without building a
    /// document (no 11 MB tree at the peak); any other content is parsed
    /// by the pugixml port. The two give the same sets: see the
    /// tests.
    fn load_file(xmlpath: &str) -> Self {
        let bytes = std::fs::read(xmlpath).ok();
        if let Some(roms) = bytes.as_deref().and_then(Self::read_flat) {
            log::info!("Parsing XML file \"{xmlpath}\"...");
            return roms;
        }
        let mut doc = XmlDocument::new();
        // the bytes read: the same parse as `load_file`'s, without reading
        // the file again
        let result = match &bytes {
            Some(bytes) => doc.load_buffer(bytes),
            None => doc.load_file(xmlpath),
        };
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

    /// [`ArcadeRoms::from_document`] read straight from the bytes of a
    /// file of the bundled one's shape: valid UTF-8 (a UTF-8 BOM skipped,
    /// as pugixml does: Batocera's MAME 0.280 file starts with one), an
    /// optional `<?xml ...?>` declaration, comments and whitespace, then a
    /// `<roms>` element without attributes holding only whitespace,
    /// comments and empty `<rom .../>` elements; attribute values without
    /// `<`, tabs or line breaks, and with the five named references only.
    /// `None` for anything else (the caller parses the file with pugixml).
    fn read_flat(bytes: &[u8]) -> Option<Self> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        // a NUL ends pugixml's buffer early (an error, or less content)
        if bytes.contains(&0) {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        let b = text.as_bytes();
        let is_space = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r');
        let skip_space = |mut i: usize| {
            while b.get(i).is_some_and(|&c| is_space(c)) {
                i += 1;
            }
            i
        };
        // whitespace and comments from `i`: the position after them
        let skip_misc = |mut i: usize| -> Option<usize> {
            loop {
                i = skip_space(i);
                if !b[i..].starts_with(b"<!--") {
                    return Some(i);
                }
                i += 4 + text[i + 4..].find("-->")? + 3;
            }
        };

        let mut i = 0;
        if b.starts_with(b"<?xml") && b.get(5).is_some_and(|&c| is_space(c)) {
            i = text.find("?>")? + 2;
        }
        i = skip_misc(i)?;
        if !b[i..].starts_with(b"<roms>") {
            return None;
        }
        i += 6;

        let mut roms = Self::default();
        let mut decoded = String::new();
        let mut name_decoded = String::new();
        loop {
            i = skip_misc(i)?;
            if b[i..].starts_with(b"</roms") {
                i = skip_space(i + 6);
                if b.get(i) != Some(&b'>') {
                    return None;
                }
                break;
            }
            if !(b[i..].starts_with(b"<rom") && b.get(i + 4).is_some_and(|&c| is_space(c))) {
                return None;
            }
            i += 4;
            let ([id, name, device, bios, vert, _], after) = rom_attributes(text, i)?;
            i = after;

            let Some(id) = id else {
                continue;
            };
            let id = decode_references(id, &mut decoded)?;
            if device == Some("true") {
                roms.push(id, "", ArcadeRomType::DEVICE);
            } else if bios == Some("true") {
                roms.push(id, "", ArcadeRomType::BIOS);
            } else if let Some(name) = name {
                let name = decode_references(name, &mut name_decoded)?;
                let flags = if vert == Some("true") {
                    ArcadeRomType::VERTICAL
                } else {
                    ArcadeRomType::NONE
                };
                roms.push(id, name, flags);
            }
        }
        // after the root: whitespace and comments only
        if skip_misc(i + 1)? != b.len() {
            return None;
        }

        roms.finish();
        Some(roms)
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
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there is no set.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A game of `gamesdb.xml`: its id and input device flags.
type GameEntry = (Box<str>, ArcadeRomType);

/// A game of `gamesdb.xml` whose gun names its peripheral: id, peripheral.
type GunTypeEntry = (Box<str>, Box<str>);

/// An `arcade` game of `gamesdb.xml`: id, name, input device flags.
type ArcadeGame = (Box<str>, Box<str>, ArcadeRomType);

/// The games of `gamesdb.xml` (the rest of Batocera's `MameNames()`).
#[derive(Debug, Default)]
pub struct GamesDb {
    /// The `arcade` system's games (the part of `mArcadeRoms` read from
    /// gamesdb.xml), sorted by id.
    arcade: Vec<ArcadeGame>,
    /// `mNonArcadeGames`, `mNonArcadeGunGames`, `mNonArcadeWheelGames`,
    /// `mNonArcadeTrackballGames`, `mNonArcadeSpinnerGames`: per system
    /// name having games with an input device, the ids of all its games
    /// and their flags, sorted by id.
    systems: HashMap<String, Vec<GameEntry>>,
    /// Not in Batocera's ES (its `configgen` reads them): per system name,
    /// the ids of the games whose `<gun>` names a peripheral
    /// (`type="justifier"`), for the MiSTer Sinden cores' gun option
    /// ([`gun_type`]).
    gun_types: HashMap<String, Vec<GunTypeEntry>>,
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
        let mut gun_types: HashMap<String, BTreeMap<Box<str>, Box<str>>> = HashMap::new();

        for system_node in systems.children_named("system") {
            let Some(system_names) = system_node.attribute("id") else {
                continue;
            };

            // The games of the node: last name of an id, union of its
            // flags (Batocera's per-kind sets and `allGamesNames`).
            let mut all_games: BTreeMap<&str, (&str, ArcadeRomType)> = BTreeMap::new();
            // the games whose gun names its peripheral (last one wins)
            let mut gun_peripherals: BTreeMap<&str, &str> = BTreeMap::new();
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
                if let Some(kind) = game_node
                    .child("gun")
                    .and_then(|gun| gun.attribute("type"))
                    .map(crate::core::utils::pugixml::XmlAttribute::value)
                    .filter(|kind| !kind.is_empty())
                {
                    gun_peripherals.insert(game_id, kind);
                }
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
                    // every id, with or without an input device: a name
                    // equal to one takes only its flags (upstream
                    // 2d9ba704, `mNonArcadeGames`)
                    let games = non_arcade.entry(trim(system_name).to_owned()).or_default();
                    for (&id, &(_, flags)) in &all_games {
                        *games.entry(id.into()).or_default() |= flags;
                    }
                    if !gun_peripherals.is_empty() {
                        let types = gun_types.entry(trim(system_name).to_owned()).or_default();
                        for (&id, &kind) in &gun_peripherals {
                            types.insert(id.into(), kind.into());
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
                .filter(|(_, games)| games.values().any(|f| *f != ArcadeRomType::NONE))
                .map(|(system, games)| (system, games.into_iter().collect()))
                .collect(),
            gun_types: gun_types
                .into_iter()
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

    /// The input device flags of a game of `system` (not `arcade`): an
    /// id equal to its normalized name gives only its own flags (upstream
    /// 2d9ba704: `mariokart64` is no `kart` game of another id), else
    /// those of every id the name contains; `None` when the system has no
    /// games with an input device.
    fn non_arcade_flags(&self, name: &str, system: &str) -> Option<ArcadeRomType> {
        let games = self.systems.get(system)?;
        let indexed_name = get_indexed_name(name);
        if let Ok(i) = games.binary_search_by(|(id, _)| (**id).cmp(indexed_name.as_str())) {
            return Some(games[i].1);
        }
        // Preserve the historical partial-name fallback for games not
        // listed in GamesDB.
        Some(
            games
                .iter()
                .filter(|(id, _)| indexed_name.contains(&**id))
                .fold(ArcadeRomType::NONE, |acc, (_, flags)| acc | *flags),
        )
    }

    /// The peripheral the gun of a game of `system` (not `arcade`) is
    /// (`<gun type="justifier"/>`): that of the longest id its normalized
    /// name contains, matched as [`Self::non_arcade_flags`] does.
    fn gun_type(&self, name: &str, system: &str) -> Option<&str> {
        let games = self.gun_types.get(system)?;
        let indexed_name = get_indexed_name(name);
        games
            .iter()
            .filter(|(id, _)| indexed_name.contains(&**id))
            .max_by_key(|(id, _)| id.len())
            .map(|(_, kind)| &**kind)
    }
}

/// The attributes [`ArcadeRoms::read_flat`] reads of a `<rom` element
/// whose attributes start at `i` (`id`, `name`, `device`, `bios`, `vert`,
/// `cloneof`: the first value of each, pugixml's `attribute(name)`), and the
/// position after its `/>`; `None` for what that reader leaves to
/// pugixml.
fn rom_attributes(text: &str, mut i: usize) -> Option<([Option<&str>; 6], usize)> {
    let b = text.as_bytes();
    let skip_space = |mut i: usize| {
        while b
            .get(i)
            .is_some_and(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
        {
            i += 1;
        }
        i
    };
    let mut values = [None; 6];
    loop {
        let before = i;
        i = skip_space(i);
        if b[i..].starts_with(b"/>") {
            return Some((values, i + 2));
        }
        // attributes are separated by whitespace
        if i == before {
            return None;
        }
        let name_start = i;
        while b
            .get(i)
            .is_some_and(|&c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'-' | b'.'))
        {
            i += 1;
        }
        let attribute = &b[name_start..i];
        i = skip_space(i);
        if attribute.is_empty() || b.get(i) != Some(&b'=') {
            return None;
        }
        i = skip_space(i + 1);
        let quote = *b.get(i)?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let value_start = i + 1;
        let len = b[value_start..].iter().position(|&c| c == quote)?;
        let value = &text[value_start..value_start + len];
        i = value_start + len + 1;
        if value
            .bytes()
            .any(|c| matches!(c, b'<' | b'\t' | b'\n' | b'\r'))
        {
            return None;
        }
        // a flag compared undecoded: a reference could spell "true"
        if matches!(attribute, b"device" | b"bios" | b"vert") && value.contains('&') {
            return None;
        }
        let slot = match attribute {
            b"id" => 0,
            b"name" => 1,
            b"device" => 2,
            b"bios" => 3,
            b"vert" => 4,
            b"cloneof" => 5,
            _ => continue,
        };
        if values[slot].is_none() {
            values[slot] = Some(value);
        }
    }
}

/// An attribute value with its references decoded (in `buf` when it has
/// some); `None` for a reference other than the five named ones.
fn decode_references<'a>(value: &'a str, buf: &'a mut String) -> Option<&'a str> {
    if !value.contains('&') {
        return Some(value);
    }
    buf.clear();
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        buf.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let (c, len) = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ]
        .iter()
        .find(|(entity, _)| rest.starts_with(entity))
        .map(|(entity, c)| (*c, entity.len()))?;
        buf.push(c);
        rest = &rest[len..];
    }
    buf.push_str(rest);
    Some(buf)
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
    const KEY: &str = "mame_names::arcade_roms";
    es_log::shared_ref(KEY);
    ARCADE_ROMS.get_or_init(|| {
        es_log::shared_init(KEY, || {
            let xmlpath = resource_manager::get_resource_path(":/arcaderoms.xml");
            if !file_system_util::exists(&xmlpath) {
                return ArcadeRoms::default();
            }
            ArcadeRoms::load_file(&xmlpath)
        })
    })
}

fn games_db() -> &'static GamesDb {
    const KEY: &str = "mame_names::games_db";
    es_log::shared_ref(KEY);
    GAMES_DB.get_or_init(|| {
        es_log::shared_init(KEY, || {
            let xmlpath = resource_manager::get_resource_path(":/gamesdb.xml");
            if !file_system_util::exists(&xmlpath) {
                return GamesDb::default();
            }
            GamesDb::load_file(&xmlpath)
        })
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

/// The parents of the arcade sets `names` (Batocera's `getCloneOf`), by
/// set: only those having one.
///
/// `arcaderoms.xml` is read once for the whole list and nothing is kept:
/// the parents are asked for when the versions of games are grouped
/// (`file_data::versions`), and once per list. Not read when no name can
/// be a set's. A file of another shape than the bundled one gives none.
#[must_use]
pub fn clones_of(names: &[&str]) -> HashMap<String, String> {
    if !names.iter().any(|n| may_be_rom_id(n)) {
        return HashMap::new();
    }
    let path = resource_manager::get_resource_path(":/arcaderoms.xml");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    clones_in(&text, &names.iter().copied().collect())
}

/// [`clones_of`] in the text of an `arcaderoms.xml`.
fn clones_in(text: &str, names: &HashSet<&str>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut at = 0;
    while let Some(i) = text[at..].find("<rom ") {
        let start = at + i + 4;
        let Some(([Some(id), .., clone_of], after)) = rom_attributes(text, start) else {
            at = start;
            continue;
        };
        at = after;
        if let Some(parent) = clone_of
            && !parent.is_empty()
            && names.contains(id)
        {
            out.insert(id.to_owned(), parent.to_owned());
        }
    }
    out
}

/// Batocera's `isVertical(name)`: a vertical arcade game.
pub fn is_vertical(name: &str) -> bool {
    rom_flags(name).contains(ArcadeRomType::VERTICAL)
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
        if !db.systems.contains_key(system_name)
            || (may_be_rom_id(name) && arcade_roms().contains(name))
        {
            return ArcadeRomType::NONE;
        }
        // if none is found : test on non normed names (aka triforce, teknoparrot)
    }

    db.non_arcade_flags(name, system_name)
        .unwrap_or(ArcadeRomType::NONE)
}

/// The peripheral `gamesdb.xml` names for the gun of a game of a
/// non-arcade system (`<gun type="justifier"/>`), when it names one: its
/// file stem `name` and the name of its system, matched as
/// [`input_flags`] does. Not in Batocera's ES; read only for a light gun
/// game launched on a MiSTer Sinden core.
#[must_use]
pub fn gun_type(name: &str, system_name: &str) -> Option<&'static str> {
    games_db().gun_type(name, system_name)
}

/// Batocera's `isLightgun(name, systemName, isArcade)`.
#[cfg(test)]
pub fn is_lightgun(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::LIGHTGUN)
}

/// Batocera's `isWheel(name, systemName, isArcade)`.
#[cfg(test)]
pub fn is_wheel(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::WHEEL)
}

/// Batocera's `isTrackball(name, systemName, isArcade)`.
#[cfg(test)]
pub fn is_trackball(name: &str, system_name: &str, is_arcade: bool) -> bool {
    input_flags(name, system_name, is_arcade).contains(ArcadeRomType::TRACKBALL)
}

/// Batocera's `isSpinner(name, systemName, isArcade)`.
#[cfg(test)]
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
    fn parents_of_arcade_sets() {
        let text = "<roms><rom id=\"1942\" name=\"1942\"/>\
            <rom id=\"1942a\" name=\"1942 (A)\" cloneof=\"1942\"/>\
            <rom id=\"1942b\" cloneof='1942' name=\"1942 (B)\" vert=\"true\"/>\
            <rom id=\"dev\" device=\"true\"/></roms>";
        let names = HashSet::from(["1942", "1942b", "dev", "other"]);
        let found = clones_in(text, &names);
        assert_eq!(found.len(), 1);
        assert_eq!(found["1942b"], "1942");
        assert!(clones_in("<rom ", &names).is_empty());

        // the bundled file; names no set can have read nothing
        let _guard = test_lock::lock();
        let found = clones_of(&["10yardj", "10yard", "mslug"]);
        assert_eq!(found.len(), 1);
        assert_eq!(found["10yardj"], "10yard");
        assert!(clones_of(&["Some Game (USA)"]).is_empty());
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

    /// What ES reads from `text` (the pugixml port, ES's loops), `None`
    /// when it does not parse.
    fn dom(text: &[u8], tag: &str, fields: &[&str]) -> Option<Vec<NameList>> {
        let mut doc = XmlDocument::new();
        doc.load_buffer(text)
            .ok()
            .then(|| dom_names(doc.root(), tag, fields))
    }

    /// The reader without document gives ES's names whenever it accepts a
    /// file; files outside its shape go to pugixml.
    #[test]
    fn flat_lists_match_the_document() {
        let accepted: &[&str] = &[
            "<!-- c -->\n<game>\n\t<mamename>a</mamename>\n\t<realname>A &amp; B &lt;&gt;&quot;&apos;</realname>\n</game>\n",
            "<game><mamename>a</mamename><realname>A</realname></game><game><realname>R</realname><mamename>m</mamename></game>",
            "<game><mamename> a b </mamename><realname>  </realname></game>",
            "<game><mamename></mamename></game><other><mamename>x</mamename></other><game></game>",
            "<game><mamename>a</mamename><mamename>b</mamename><realname></realname><realname>c</realname></game>",
            "<game>own<mamename>a</mamename>more</game><game>\n</game>",
            "<bios>3do</bios>\n<bios> x </bios><bios></bios><bios>\t</bios><bios><x>y</x>z</bios><bios>é&gt;</bios><b>q</b>",
            "<!---->  <bios>a</bios> <!-- <bios>no</bios> --> <bios>b</bios>",
            "<bios>a>b</bios>",
        ];
        let rejected: &[&[u8]] = &[
            b"",
            b"<!-- only -->",
            b"<?xml version=\"1.0\"?><bios>a</bios>",
            b"\xef\xbb\xbf<bios>a</bios>",
            b"<bios id='1'>a</bios>",
            b"<bios >a</bios>",
            b"<bios>a</bios >",
            b"<bios/>",
            b"<bios>a&#65;</bios>",
            b"<bios>a&nbsp;</bios>",
            b"<bios>a\r\n</bios>",
            b"<bios>a</bios>\r\n",
            b"<bios>a\0</bios>",
            b"<bios><!-- c -->a</bios>",
            b"<bios><![CDATA[a]]></bios>",
            b"<bios>a</bio>",
            b"<bios>a",
            b"<game><mamename><x/></mamename></game>",
            b"<game><mamename>a</mamename></game>top text",
            b"<bios>caf\xe9</bios>",
            b"<\xc3\xa9>a</\xc3\xa9>",
            b"<!-- unterminated",
        ];
        let shapes: [(&str, &[&str]); 3] = [
            ("game", &["mamename", "realname"]),
            ("bios", &[]),
            ("device", &[]),
        ];
        for text in accepted {
            for (tag, fields) in shapes {
                let fast = read_flat_list(text.as_bytes(), tag, fields);
                assert!(fast.is_some(), "{text:?} rejected");
                assert_eq!(fast, dom(text.as_bytes(), tag, fields), "{text:?} {tag}");
            }
        }
        for text in rejected {
            for (tag, fields) in shapes {
                assert_eq!(read_flat_list(text, tag, fields), None, "{text:?} accepted");
            }
        }
    }

    /// The bundled files take the reader without document.
    #[test]
    fn bundled_files_are_flat_lists() {
        for (file, tag, fields) in [
            ("mamenames.xml", "game", &["mamename", "realname"][..]),
            ("mamebioses.xml", "bios", &[]),
            ("mamedevices.xml", "device", &[]),
        ] {
            let path = format!("{}/resources/{file}", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(path).unwrap();
            let fast = read_flat_list(&bytes, tag, fields).expect(file);
            assert_eq!(Some(fast), dom(&bytes, tag, fields), "{file}");
        }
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
    <game id="duckhuntpro"><controller/></game>
    <game id="default"><gun/></game>
  </system>
  <system id="psx, ps2"><game id="gcon"><gun/><trackball/></game></system>
  <system id="megacd">
    <game id="lethalenforcers"><gun type="justifier"/></game>
    <game id="lethalenforcersii"><gun type="other"/></game>
    <game id="battleclash"><gun/></game>
    <game id="emptytype"><gun type=""/></game>
  </system>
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

    /// The sets of two readings, compared.
    fn same_roms(a: &ArcadeRoms, b: &ArcadeRoms) -> bool {
        a.arena == b.arena
            && a.entries.len() == b.entries.len()
            && a.entries.iter().zip(&b.entries).all(|(x, y)| {
                (x.start, x.id_len, x.name_len, x.flags) == (y.start, y.id_len, y.name_len, y.flags)
            })
    }

    #[test]
    fn flat_arcade_roms_match_the_document() {
        let flat = ArcadeRoms::read_flat(ROMS.as_bytes()).unwrap();
        assert!(same_roms(&flat, &ArcadeRoms::load_string(ROMS)));
        // references, single quotes, comments, spaces around `=`
        let xml = "<!-- c --><roms>\n<!-- <rom id=\"no\"/> -->\n\
            <rom id='q&amp;a' name = \"Q &quot;&amp;&quot; A\"/>\
            <rom  id=\"v\" vert=\"true\" vert=\"false\" name=\"V\" other=\"&#1;\"/></roms>\n<!-- end -->";
        let flat = ArcadeRoms::read_flat(xml.as_bytes()).unwrap();
        assert!(same_roms(&flat, &ArcadeRoms::load_string(xml)));
        assert_eq!(flat.display_name("q&a"), Some("Q \"&\" A"));
        assert_eq!(flat.flags("v"), ArcadeRomType::VERTICAL);
        // a UTF-8 BOM, skipped as pugixml does
        let xml = "\u{feff}<?xml version=\"1.0\"?><roms><rom id=\"b\" name=\"B\"/></roms>";
        let flat = ArcadeRoms::read_flat(xml.as_bytes()).unwrap();
        assert!(same_roms(&flat, &ArcadeRoms::load_string(xml)));
        assert_eq!(flat.display_name("b"), Some("B"));
        // anything else is left to pugixml
        for xml in [
            "<roms a=\"1\"></roms>",
            "<other/>",
            "<roms><rom id=\"x\" name=\"X\"></rom></roms>",
            "<roms><rom id=\"x\"name=\"X\"/></roms>",
            "<roms><rom id=\"x\" name=\"&#88;\"/></roms>",
            "<roms><rom id=\"x\" device=\"&#116;rue\"/></roms>",
            "<roms><rom id=\"x\" name=\"a\tb\"/></roms>",
            "<roms>text<rom id=\"x\"/></roms>",
            "<roms><rom id=\"x\"/></roms><roms/>",
            "<roms><rom id=\"x\"/>",
        ] {
            assert!(ArcadeRoms::read_flat(xml.as_bytes()).is_none(), "{xml}");
        }
    }

    #[test]
    fn bundled_arcade_roms_are_flat() {
        let path = format!("{}/resources/arcaderoms.xml", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(&path).unwrap();
        let flat = ArcadeRoms::read_flat(&bytes).expect("arcaderoms.xml");
        let mut doc = XmlDocument::new();
        assert!(doc.load_buffer(&bytes).ok());
        assert!(same_roms(&flat, &ArcadeRoms::from_document(&doc, &path)));
        assert!(same_roms(&flat, &ArcadeRoms::load_file(&path)));
    }

    /// The bundled files have the sizes and id shapes [`ES_IDS`] and
    /// [`ROM_IDS`] pin: when a file is updated, update them.
    #[test]
    fn bundled_ids_have_the_pinned_shapes() {
        let read = |file: &str| {
            std::fs::read(format!("{}/resources/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap()
        };
        for shape in [&ES_IDS, &ROM_IDS] {
            for (resource, size) in shape.files {
                let file = resource.trim_start_matches(":/");
                assert_eq!(read(file).len() as u64, *size, "{file}: update its size");
            }
        }
        let mut longest = 0;
        for (file, tag, fields) in [
            ("mamenames.xml", "game", &["mamename"][..]),
            ("mamebioses.xml", "bios", &[]),
            ("mamedevices.xml", "device", &[]),
        ] {
            let list = read_flat_list(&read(file), tag, fields).unwrap().remove(0);
            for i in 0..list.len() {
                assert!(ES_IDS.fits(list.get(i)), "{file}: {}", list.get(i));
                longest = longest.max(list.get(i).len());
            }
        }
        assert_eq!(longest, ES_IDS.max_len);
        let roms = ArcadeRoms::read_flat(&read("arcaderoms.xml")).unwrap();
        let ids: Vec<&str> = roms
            .entries
            .iter()
            .map(|e| ArcadeRoms::id_in(&roms.arena, e))
            .collect();
        assert!(ids.iter().all(|id| ROM_IDS.fits(id)));
        assert_eq!(ids.iter().map(|id| id.len()).max(), Some(ROM_IDS.max_len));

        // MiSTer's MRA stems are of neither shape: no file is read for them
        for stem in [
            "Pac-Man (Midway)",
            "1942 (Revision B)",
            "Donkey Kong",
            "Ms. Pac-Man",
        ] {
            assert!(!ES_IDS.fits(stem) && !ROM_IDS.fits(stem), "{stem}");
        }
        assert!(ES_IDS.fits("sf2") && ROM_IDS.fits("KL5C80A12") && !ES_IDS.fits("KL5C80A12"));
        assert!(!ES_IDS.fits(&"a".repeat(31)) && !ROM_IDS.fits(&"a".repeat(33)));
    }

    /// A name of neither shape answers as a set the files do not list.
    #[test]
    fn names_of_no_id_shape_are_unknown_sets() {
        let _lock = crate::core::test_lock::lock();
        assert!(ES_IDS.applies() && ROM_IDS.applies());
        let mut names = MameNames::new();
        let roms = arcade_roms();
        for stem in [
            "Pac-Man (Midway)",
            "Donkey Kong",
            "SF2",
            " sf2",
            "sf2 ",
            "Sf-2",
        ] {
            if !ES_IDS.fits(stem) {
                assert!(!names.knows(stem), "{stem}");
            }
            if !ROM_IDS.fits(stem) {
                assert!(!roms.contains(stem), "{stem}");
            }
            assert_eq!(get_real_name(stem), stem);
            assert!(!is_bios(stem) && !is_device(stem) && !is_vertical(stem));
        }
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
        // upstream 2d9ba704: a name equal to an id takes only its flags,
        // whatever shorter ids it contains
        assert_eq!(
            flags("Duck Hunt Pro (USA)", "nes"),
            Some(ArcadeRomType::NONE)
        );
        assert_eq!(
            flags("Duck Hunt Pro Plus", "nes"),
            Some(ArcadeRomType::LIGHTGUN)
        );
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

        // the gun's peripheral, by the longest id the name contains
        let kind = |name: &str, system: &str| db.gun_type(name, system);
        assert_eq!(kind("Lethal Enforcers (USA)", "megacd"), Some("justifier"));
        assert_eq!(kind("Lethal Enforcers II (USA)", "megacd"), Some("other"));
        assert_eq!(kind("Battle Clash (USA)", "megacd"), None);
        assert_eq!(kind("Empty Type", "megacd"), None);
        assert_eq!(kind("Lethal Enforcers", "nes"), None);
        assert_eq!(kind("GCon", "psx"), None);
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
        assert_eq!(roms.len(), 61114);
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
        // the Justifier games of the Sinden cores' systems
        assert_eq!(
            db.gun_type("Lethal Enforcers (USA)", "psx"),
            Some("justifier")
        );
        assert_eq!(db.gun_type("Area 51 (USA)", "psx"), Some("justifier"));
        assert_eq!(db.gun_type("Time Crisis (USA)", "psx"), None);
        assert_eq!(
            db.gun_type("Lethal Enforcers II - Gun Fighters (USA)", "megacd"),
            Some("justifier")
        );
        assert_eq!(
            db.gun_type("Lethal Enforcers (USA)", "snes"),
            Some("justifier")
        );
        assert_eq!(db.gun_type("Battle Clash (USA)", "snes"), None);
    }

    #[test]
    fn arcade_asset_ids_read_the_flagged_sets() {
        let xml = "<?xml version=\"1.0\"?>\n<roms>\n\
            \t<rom id=\"a\" name=\"A &amp; B\" />\n\
            \t<rom id=\"b\" device=\"true\" />\n\
            \t<rom\n\tbios = 'true'\tid='c'/>\n\
            \t<rom id=\"d\" bios=\"false\" name=\"x/y>z\"/>\n\
            \t<!-- <rom id=\"e\" device=\"true\"/> -->\n\
            \t<rom id=\"f\" vert=\"true\" name=\"f\"></rom>\n\
            \t<rom id=\"g\" name=\"a>b\" device=\"true\"/>\n\
            \t<rom id=\"h\" name='x' bios=\"true\"/>\n\
            </roms>\n";
        // (the commented one too: more names is only slower)
        assert_eq!(
            arcade_asset_ids(xml.as_bytes()),
            Some(vec!["b", "c", "e", "g", "h"])
        );
        // values pugixml would change, or text it cannot be sure about
        for bad in [
            "<roms><rom id=\"a&amp;\" bios=\"true\"/></roms>",
            "<roms><rom id=\"a\" bios=\"tr&#117;e\"/></roms>",
            "<roms><rom id=\"a\tb\" bios=\"true\"/></roms>",
            "<roms><rom id=\"a\" bios=true/></roms>",
            "<roms><rom id=\"a\" bios=\"true/></roms>",
            "<roms><rom id=\"a\" name=\"x<y\" device=\"true\"/></roms>",
            "<roms><rom id=\"a\" device",
        ] {
            assert_eq!(arcade_asset_ids(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(arcade_asset_ids(b"<roms><rom id=\"a\"\0/></roms>"), None);
        assert_eq!(arcade_asset_ids(b"<roms></roms>"), Some(vec![]));
        // an element written in a value: one name more, only slower
        assert_eq!(
            arcade_asset_ids(b"<roms><rom id=\"a\" name=\"<rom id='b' device='true'/>\"/></roms>"),
            Some(vec!["b"])
        );
    }

    #[test]
    fn asset_candidates_hold_every_bios_and_device_set() {
        let _lock = crate::core::test_lock::lock();
        let candidates = AssetCandidates::load().expect("the bundled files are read");
        let names = MameNames::new();
        let roms = ArcadeRoms::load_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/arcaderoms.xml"
        ));
        // every set the tables flag is a candidate...
        let flagged = |e: &RomEntry| {
            e.flags.contains(ArcadeRomType::BIOS) || e.flags.contains(ArcadeRomType::DEVICE)
        };
        for list in [&names.mame_bioses, &names.mame_devices] {
            for i in 0..list.len() {
                assert!(candidates.0.find(list.get(i)).is_some(), "{}", list.get(i));
            }
        }
        let mut flagged_sets = 0;
        for e in roms.entries.iter().filter(|e| flagged(e)) {
            let id = ArcadeRoms::id_in(&roms.arena, e);
            assert!(candidates.0.find(id).is_some(), "{id}");
            flagged_sets += 1;
        }
        assert!(flagged_sets > 6000, "{flagged_sets}");
        // ... so a name outside them is none (checked on every name the
        // files know, and some they don't)
        init();
        let mut all: Vec<&str> = (0..names.mame_names.len())
            .map(|i| names.mame_names.get(i))
            .chain(
                roms.entries
                    .iter()
                    .map(|e| ArcadeRoms::id_in(&roms.arena, e)),
            )
            .chain(["", "unknown", "neogeo", "Neogeo", "24c01", "sf2"])
            .collect();
        all.dedup();
        for name in all {
            if !may_be_bios_or_device(name) {
                assert!(!is_bios_or_device(name), "{name}");
            }
        }
        assert!(may_be_bios_or_device("neogeo"));
        assert!(may_be_bios_or_device("09825_67907"));
        assert!(!may_be_bios_or_device("sf2"));
        assert!(!may_be_bios_or_device("ARCADE Game 00001"));
    }

    #[test]
    fn the_known_ids_filters_hold_every_listed_name() {
        let _lock = crate::core::test_lock::lock();
        // the bundled files: the filters apply
        assert!(known_ids::filters_apply());
        let names = MameNames::new();
        let roms = ArcadeRoms::load_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/arcaderoms.xml"
        ));
        let db = GamesDb::load_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/gamesdb.xml"
        ));
        let candidates = AssetCandidates::load().expect("the bundled files are read");
        let mut checked = 0;
        for list in [&names.mame_names, &names.mame_bioses, &names.mame_devices] {
            for i in 0..list.len() {
                assert!(known_ids::may_be_listed(list.get(i)), "{}", list.get(i));
                checked += 1;
            }
        }
        for list in [&names.mame_bioses, &names.mame_devices, &candidates.0] {
            for i in 0..list.len() {
                assert!(known_ids::may_be_asset(list.get(i)), "{}", list.get(i));
            }
        }
        for e in &roms.entries {
            let id = ArcadeRoms::id_in(&roms.arena, e);
            assert!(known_ids::may_be_listed(id), "{id}");
            if e.flags.contains(ArcadeRomType::BIOS) || e.flags.contains(ArcadeRomType::DEVICE) {
                assert!(known_ids::may_be_asset(id), "{id}");
            }
            checked += 1;
        }
        for (id, _, _) in &db.arcade {
            assert!(known_ids::may_be_listed(id), "{id}");
            checked += 1;
        }
        assert!(checked > 90_000, "{checked}");
        // the board's arcade folders and MRA stems: listed nowhere, answered
        // without the files, as the files answer
        for name in [
            "_alternatives",
            "cores",
            "_APB",
            "_720_Degrees",
            "Pac-Man (Midway)",
            "King and Balloon (US)",
            "Black Hole",
            "ASO",
            "Pengo",
        ] {
            assert!(!known_ids::may_be_listed(name), "{name}");
            assert!(!known_ids::may_be_asset(name), "{name}");
            assert_eq!(get_real_name(name), name);
            assert!(!is_bios(name) && !is_device(name) && !may_be_bios_or_device(name));
        }
        // a game of a MAME id: named through the files, no BIOS candidate
        assert!(known_ids::may_be_listed("megaforcu"));
        assert!(!known_ids::may_be_asset("megaforcu"));
        assert!(known_ids::may_be_asset("neogeo"));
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
