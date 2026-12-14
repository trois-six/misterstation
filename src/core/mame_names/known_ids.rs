//! Not in ES nor Batocera (performance): the names the bundled arcade
//! databases list, as Bloom filters made at build time (`build.rs`).
//!
//! An arcade or Neo Geo system hides its BIOS and device sets and names
//! its files and folders through MAME names, then Batocera's fallbacks
//! (`arcaderoms.xml`, then `gamesdb.xml`). A name none of them lists
//! (MiSTer's `_Arcade/cores` and `_Arcade/_alternatives` folders and the
//! 360 folders in it, `_APB`, `_720_Degrees`..., its `.mra` stems)
//! read and parsed the files (up to 8 MB, about 0.6 s of the DE10-Nano's
//! CPU) to answer with the name itself, and any file of an id's shape
//! read the three files of the BIOS and device candidates. Two filters
//! answer first: the names any lookup can find, and the BIOS and device
//! sets. Same names, same hidden sets; a false "maybe" (about one in 3
//! million unlisted names, one in 500 million names of no BIOS or device
//! set) only costs the lookup it costs today.
//!
//! The filters apply only when every file at its resource path has the
//! bundled copy's size (one `stat` each, once): another copy (a user's
//! `~/.emulationstation/resources`, an updated database) is always read.

use std::sync::OnceLock;

use crate::core::resources::resource_manager;

include!("known_ids_hash.rs");

/// The databases, in the order of the sizes in the filters' header
/// (`build.rs`, `known_ids`).
const FILES: [&str; 5] = [
    ":/mamenames.xml",
    ":/mamebioses.xml",
    ":/mamedevices.xml",
    ":/arcaderoms.xml",
    ":/gamesdb.xml",
];

/// `"KIDS"`, the little-endian `u32` hash count, the five files' `u64`
/// sizes, then two filters (the listed names, the BIOS and device sets),
/// each a `u64` bit count and its bits (bit `i` in byte `i / 8`, bit
/// `i % 8`). Empty when the build found a database missing.
static FILTERS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/known_ids.bin"));

/// One Bloom filter.
struct Bloom {
    bits: u64,
    set: &'static [u8],
}

impl Bloom {
    /// The filter at the start of `data`, and what follows it.
    fn parse(data: &'static [u8]) -> Option<(Self, &'static [u8])> {
        let bits = le_u64(data)?;
        let end = usize::try_from(bits.div_ceil(8)).ok()?.checked_add(8)?;
        let set = data.get(8..end)?;
        (bits > 0).then_some((Self { bits, set }, data.get(end..)?))
    }

    fn contains(&self, name: &str, hashes: u32) -> bool {
        known_ids_positions(name.as_bytes(), self.bits, hashes).all(|i| {
            usize::try_from(i / 8)
                .ok()
                .and_then(|byte| self.set.get(byte))
                .is_some_and(|byte| byte & (1 << (i % 8)) != 0)
        })
    }
}

struct Filters {
    hashes: u32,
    sizes: [u64; FILES.len()],
    listed: Bloom,
    assets: Bloom,
}

fn le_u64(b: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(..8)?.try_into().ok()?))
}

impl Filters {
    fn parse(data: &'static [u8]) -> Option<Self> {
        if data.get(..4)? != b"KIDS" {
            return None;
        }
        let hashes = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?);
        let mut sizes = [0; FILES.len()];
        for (i, size) in sizes.iter_mut().enumerate() {
            *size = le_u64(data.get(8 + 8 * i..)?)?;
        }
        let rest = data.get(8 + 8 * FILES.len()..)?;
        let (listed, rest) = Bloom::parse(rest)?;
        let (assets, _) = Bloom::parse(rest)?;
        (hashes > 0).then_some(Self {
            hashes,
            sizes,
            listed,
            assets,
        })
    }

    /// Whether the files at the resource paths are the bundled copies.
    fn apply(&self) -> bool {
        FILES.iter().zip(self.sizes).all(|(resource, size)| {
            std::fs::metadata(resource_manager::get_resource_path(resource))
                .is_ok_and(|m| m.len() == size)
        })
    }
}

/// The filters, when the build made them and the databases are the
/// bundled copies.
fn filters() -> Option<&'static Filters> {
    static FILTERS_APPLY: OnceLock<Option<Filters>> = OnceLock::new();
    FILTERS_APPLY
        .get_or_init(|| Filters::parse(FILTERS).filter(Filters::apply))
        .as_ref()
}

/// False when no bundled database lists `name` (a MAME name, a BIOS, a
/// device, an `arcaderoms.xml` id or an arcade `gamesdb.xml` id): every
/// lookup of it then finds nothing. True when one may list it, or when the
/// files are not the bundled copies.
pub fn may_be_listed(name: &str) -> bool {
    filters().is_none_or(|f| f.listed.contains(name, f.hashes))
}

/// False when `name` is certainly no BIOS or device set of the bundled
/// databases (`mamebioses.xml`, `mamedevices.xml`, a set of
/// `arcaderoms.xml` with a `bios` or `device` attribute). True when it may
/// be one, or when the files are not the bundled copies.
pub fn may_be_asset(name: &str) -> bool {
    filters().is_none_or(|f| f.assets.contains(name, f.hashes))
}

#[cfg(test)]
pub(super) fn filters_apply() -> bool {
    filters().is_some()
}
