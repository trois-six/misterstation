//! `mister::arcade_roms`: not an ES file (MiSTer platform layer).
//!
//! Hide arcade games without ROMs (Degauss parity, the owner's decision
//! of 2026-12-14; re-implemented from Degauss's documented behaviour,
//! Options → Library → Hide Arcade Games with Missing ROMs, not from its
//! code). With `MiSTerHideArcadeWithoutRoms` on (GAMELIST OPTIONS, off by
//! default as in Degauss), the scan leaves out an `.mra` at the top of an
//! arcade folder when a ROM zip it needs is not where Main_MiSTer looks
//! for it:
//!
//! * the zips an MRA needs ([`required_zips`]): each `<part>` of a `<rom>`
//!   naming a file (`name="..."`) is read from the part's `zip` attribute,
//!   else its `<rom>`'s, a `|`-separated list Main tries in order
//!   (`mra_loader.cpp`); one of them present is enough;
//! * where Main looks (`set_arcade_root`, `get_arcade_root(0)`): under its
//!   MAME root, the folder holding the first `mame` folder `findGamesDir`
//!   finds (USB drives, network share, CIFS share, then the SD card, each
//!   at its root then under `games`: Update_All's `games/mame`), else the
//!   MRA's arcade folder; `<root>/mame/<zip>`, or `<root><zip>` for a zip
//!   starting with `/` (Update_All's `/hbmame/...`);
//! * presence is read from the listing of the zip's folder (one listing per
//!   folder and scan, `mame` and `hbmame` in practice), the name compared
//!   without case as the SD card's exFAT does: no `stat` per game, and no
//!   zip is opened (its content is Main's to check at launch).
//!
//! Visible whatever the ROMs: an MRA in a sub-folder (`_Alternatives`,
//! `_Organized`...), one holding its ROMs (no part read from a zip), and
//! one this cannot tell about (unreadable, over [`MAX_MRA_SIZE`], a part
//! without a zip, a zip name that is not a `.zip`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::game_drives::Layout;
use super::spec::MisterSpec;
use crate::core::utils::file_system_util;

/// The setting: HIDE ARCADE GAMES WITHOUT ROMS.
pub const SETTING: &str = "MiSTerHideArcadeWithoutRoms";

/// The largest MRA read (MRAs carrying their ROMs as hexadecimal text can
/// be large; past this the game stays visible).
pub const MAX_MRA_SIZE: u64 = 4 * 1024 * 1024;

/// Whether the scan of the system of `spec`, listing `.mra` files
/// (`lists_mra`), may hide its arcade games (no I/O): not a system listed
/// as Main's Cores menu (the favorites, the cores).
#[must_use]
pub fn applies_to(spec: &MisterSpec, lists_mra: bool) -> bool {
    lists_mra && spec.browse.is_none()
}

/// The ROM zips the MRA `xml` needs: for each part read from a zip, the
/// zips Main tries for it, as written. A part naming no zip is left out
/// (Main cannot find it either: nothing tells what to look for).
#[must_use]
pub fn required_zips(xml: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut in_rom = false;
    let mut rom_zip = String::new();
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        // comments, declarations and CDATA (hexadecimal data is text)
        if let Some((_, end)) = [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>"), ("!", ">")]
            .into_iter()
            .find(|(start, _)| rest.starts_with(start))
        {
            rest = rest.find(end).map_or("", |i| &rest[i + end.len()..]);
            continue;
        }
        let Some(close) = tag_end(rest) else {
            break;
        };
        let tag = &rest[..close];
        rest = &rest[close + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            if name.trim().eq_ignore_ascii_case("rom") {
                in_rom = false;
            }
            continue;
        }
        let name_len = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let (name, attrs) = tag.split_at(name_len);
        let self_closing = attrs.trim_end().ends_with('/');
        if name.eq_ignore_ascii_case("rom") {
            in_rom = !self_closing;
            rom_zip = attribute(attrs, "zip").unwrap_or_default();
        } else if name.eq_ignore_ascii_case("part") && in_rom {
            let file = attribute(attrs, "name").unwrap_or_default();
            if file.is_empty() {
                continue;
            }
            let zip = attribute(attrs, "zip")
                .filter(|z| !z.is_empty())
                .unwrap_or_else(|| rom_zip.clone());
            if !zip.is_empty() {
                out.push(zip.split('|').map(str::to_owned).collect());
            }
        }
    }
    out
}

/// The end (`>`) of the tag starting `text`, quotes skipped.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// The value of the attribute `wanted` (ASCII case ignored, as Main's
/// `strcasecmp`) in a tag's attribute text, entities decoded.
fn attribute(attrs: &str, wanted: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let value = rest[eq + 1..].trim_start();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = value[1..].find(quote)? + 1;
        if key.eq_ignore_ascii_case(wanted) {
            return Some(
                value[1..end]
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&apos;", "'")
                    .replace("&amp;", "&"),
            );
        }
        rest = &value[end + 1..];
    }
}

/// Main's MAME root (`set_arcade_root`): the folder holding the first
/// `mame` folder `findGamesDir("mame")` finds, in its order, under
/// `layout`; `None` when there is none (the MRA's arcade folder is then
/// the root).
#[must_use]
pub fn mame_root(layout: &Layout) -> Option<PathBuf> {
    let mut candidates = Vec::with_capacity(16);
    for x in 0..6 {
        let usb = layout.media.join(format!("usb{x}"));
        candidates.push(usb.join("mame"));
        candidates.push(usb.join("games/mame"));
    }
    for base in [
        layout.media.join("network"),
        layout.fat.join("cifs"),
        layout.fat.clone(),
    ] {
        candidates.push(base.join("mame"));
        candidates.push(base.join("games/mame"));
    }
    candidates
        .into_iter()
        .find(|c| file_system_util::is_directory(&c.to_string_lossy()))
        .and_then(|c| c.parent().map(Path::to_path_buf))
}

/// `path` with its `.` and `..` components resolved as text.
fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The check of one scan: Main's MAME root, found once, and the listings
/// of the folders the zips are in, read once each.
pub struct Check {
    fat: PathBuf,
    mame_root: Option<PathBuf>,
    /// Folder → its entries' names, lowercase.
    listings: RefCell<HashMap<PathBuf, HashSet<String>>>,
    /// The MRA being read (kept between MRAs: one allocation per scan).
    buffer: RefCell<Vec<u8>>,
}

impl Check {
    /// The check under `layout` (MiSTer's: [`Layout::current`]).
    #[must_use]
    pub fn new(layout: &Layout) -> Self {
        Self {
            fat: layout.fat.clone(),
            mame_root: mame_root(layout),
            listings: RefCell::new(HashMap::new()),
            buffer: RefCell::new(Vec::new()),
        }
    }

    /// Whether the MRA `mra` needs a ROM zip that is missing (false when
    /// it cannot be read: the game stays visible).
    #[must_use]
    pub fn misses_roms(&self, mra: &str) -> bool {
        let mut buffer = self.buffer.borrow_mut();
        buffer.clear();
        let read = File::open(mra).and_then(|f| f.take(MAX_MRA_SIZE + 1).read_to_end(&mut buffer));
        if read.is_err() || !u64::try_from(buffer.len()).is_ok_and(|n| n <= MAX_MRA_SIZE) {
            return false;
        }
        let xml = String::from_utf8_lossy(&buffer);
        let root = self
            .mame_root
            .clone()
            .unwrap_or_else(|| super::cores::arcade_root(Path::new(mra), &self.fat));
        let missing = required_zips(&xml)
            .into_iter()
            .find(|zips| !zips.iter().any(|zip| self.has_zip(&root, zip)));
        if let Some(zips) = &missing {
            log::debug!(
                "MiSTer: \"{mra}\" hidden: no ROM zip {} under {}",
                zips.join("|"),
                root.display()
            );
        }
        missing.is_some()
    }

    /// Whether Main would find the zip `zip` (as an MRA writes it) under
    /// its MAME root `root`; true when it is not a zip (this cannot tell).
    fn has_zip(&self, root: &Path, zip: &str) -> bool {
        let is_zip = crate::core::utils::string_util::has_suffix_ignore_case(zip, ".zip");
        if !is_zip {
            return true;
        }
        let path = if zip.starts_with('/') {
            PathBuf::from(format!("{}{zip}", root.display()))
        } else {
            root.join("mame").join(zip)
        };
        let path = normalized(&path);
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return true;
        };
        let name = name.to_string_lossy().to_lowercase();
        let mut listings = self.listings.borrow_mut();
        let names = listings.entry(folder.to_path_buf()).or_insert_with(|| {
            file_system_util::get_directory_files(&folder.to_string_lossy())
                .into_iter()
                .map(|f| file_system_util::get_file_name(&f.path).to_lowercase())
                .collect()
        });
        names.contains(&name)
    }
}

#[cfg(test)]
mod tests;
