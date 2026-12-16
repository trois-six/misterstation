//! `mister::romsets`: not an ES file (platform layer).
//!
//! Neo Geo ROM sets as Main_MiSTer lists and loads them: a zipped set
//! (`mslug.zip`, MAME style) or a set folder (`mslug/`, Darksoft layout)
//! is one game when the core's catalogue, `romsets.xml`, names it. Covers
//! Main_MiSTer's `support/neogeo/neogeo_loader.cpp` (`neogeo_scan_xml`,
//! `neogeo_get_altname`, the catalogue lookup of `neogeo_romset_tx`) and
//! the `SCANO_NEOGEO` rule of `ScanDirectory` (`file_io.cpp`); the folder
//! scan using it is `SystemData::populate_folder_from`.
//!
//! What Main does, in its file browser of the Neo Geo core:
//!
//! * the catalogue of a folder is its own `romsets.xml`, else the one in
//!   the core's home folder (`HomeDir()`: the first `games/NEOGEO` in
//!   Main's storage order), read once per folder shown, at most 1000
//!   `<romset>` entries;
//! * a `.zip` or a folder whose name (the zip's without `.zip`) is one of
//!   an entry's names (`name="a,b"`: several, case ignored) is a game,
//!   titled by the entry's `altname` (`altname (b)` when found by a later
//!   name); an entry with `hide` is not listed at all;
//! * a folder holding its own `romset.xml` (one entry) is a game titled
//!   by that entry;
//! * any other zip or folder is a folder (Main browses zips like
//!   folders).
//!
//! What MiSTerStation does (see `docs/porting/mister.md`, "Neo Geo ROM
//! sets"): the same, from the folder listing the scan reads anyway. A
//! catalogue is read only when a folder of a system whose `<slot>` has
//! `romsets="1"` holds a zip or a folder that is not a game by its
//! extension, and dropped after the scan. Differences: a zip the catalogue
//! does not name is not listed (zips are not browsed, see
//! `docs/porting/mister-unpack.md`); a set the catalogue names is titled
//! by the catalogue even when it also holds a `romset.xml` (that would
//! cost a `stat` per set); an entry without `altname` keeps the file's
//! ES name (Main shows "No name").

use std::cell::OnceCell;
use std::path::Path;
use std::rc::Rc;

use crate::core::utils::file_system_util::FileInfo;
use crate::core::utils::pugixml::{XmlAttribute, XmlDocument, XmlNode};

/// The catalogue file of a folder, or of the core's home folder.
pub const CATALOGUE_FILE: &str = "romsets.xml";

/// The file making a folder one ROM set.
pub const SET_FILE: &str = "romset.xml";

/// Main's `roms[1000]`: entries past it are ignored.
const MAX_ENTRIES: usize = 1000;

/// What the catalogue says of a zip or folder name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetMatch {
    /// A set marked `hide`: not listed.
    Hidden,
    /// A set, with its title.
    Titled(String),
    /// A set whose entry has no `altname`: the file's ES name.
    Untitled,
}

/// One `<romset>` of a catalogue.
#[derive(Debug)]
struct Entry {
    altname: Option<Box<str>>,
    hide: bool,
}

/// A `romsets.xml`: the names of its entries (lowercase, sorted, the
/// first entry naming one kept, as Main's search in file order finds it).
#[derive(Debug, Default)]
pub struct Catalogue {
    entries: Vec<Entry>,
    /// (name, entry, whether it is the entry's first name)
    names: Vec<(Box<str>, u16, bool)>,
}

/// The value of the attribute `name` of `node` (case ignored; the last
/// one when repeated, as Main's loops keep it).
fn attr_ci<'a>(node: XmlNode<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .filter(|a| a.name().eq_ignore_ascii_case(name))
        .last()
        .map(XmlAttribute::value)
}

/// Every element named `romset` (case ignored) under `node`, in document
/// order (Main's SAX callback sees them at any depth).
fn for_each_romset<'a>(node: XmlNode<'a>, f: &mut impl FnMut(XmlNode<'a>) -> bool) -> bool {
    for child in node.children().filter(|n| n.is_element()) {
        if child.name().eq_ignore_ascii_case("romset") && !f(child) {
            return false;
        }
        if !for_each_romset(child, f) {
            return false;
        }
    }
    true
}

impl Catalogue {
    /// Reads `path`; `None` when it cannot be read or parsed.
    #[must_use]
    pub fn load(path: &str) -> Option<Self> {
        let mut doc = XmlDocument::new();
        let result = doc.load_file(path);
        if !result.ok() {
            log::warn!(
                "MiSTer: Neo Geo catalogue \"{path}\" not read ({}): its ROM sets are not listed",
                result.description()
            );
            return None;
        }
        let catalogue = Self::from_document(&doc);
        log::debug!(
            "MiSTer: Neo Geo catalogue \"{path}\": {} sets",
            catalogue.entries.len()
        );
        Some(catalogue)
    }

    /// The catalogue of a parsed `romsets.xml`.
    #[must_use]
    pub fn from_document(doc: &XmlDocument) -> Self {
        let mut catalogue = Self::default();
        for_each_romset(doc.root(), &mut |node| {
            if catalogue.entries.len() >= MAX_ENTRIES {
                return false;
            }
            catalogue.add(node);
            true
        });
        // stable: the first entry naming a set wins
        catalogue.names.sort_by(|a, b| a.0.cmp(&b.0));
        catalogue.names.dedup_by(|b, a| a.0 == b.0);
        catalogue
    }

    /// Adds one `<romset>` (Main's `xml_scan`).
    fn add(&mut self, node: XmlNode<'_>) {
        let index = u16::try_from(self.entries.len()).unwrap_or(u16::MAX);
        // a name with commas lists several (Main searches ",name," in it,
        // the spaces kept)
        if let Some(names) = attr_ci(node, "name") {
            for (i, name) in names.split(',').filter(|n| !n.is_empty()).enumerate() {
                self.names
                    .push((name.to_ascii_lowercase().into_boxed_str(), index, i == 0));
            }
        }
        self.entries.push(Entry {
            altname: attr_ci(node, "altname")
                .filter(|a| !a.is_empty())
                .map(Into::into),
            hide: attr_ci(node, "hide").is_some(),
        });
    }

    /// The number of entries.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    /// What the catalogue says of the set `name` (a folder's name, a zip's
    /// without `.zip`), Main's `neogeo_get_altname`; `None` when no entry
    /// names it.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<SetMatch> {
        let key = name.to_ascii_lowercase();
        let i = self
            .names
            .binary_search_by(|(n, _, _)| (**n).cmp(key.as_str()))
            .ok()?;
        let (_, index, first) = &self.names[i];
        let entry = &self.entries[usize::from(*index)];
        if entry.hide {
            return Some(SetMatch::Hidden);
        }
        Some(match &entry.altname {
            None => SetMatch::Untitled,
            Some(title) if *first => SetMatch::Titled(title.to_string()),
            // a later name of the entry: Main prints it after the title,
            // spelled as on the card
            Some(title) => SetMatch::Titled(format!("{title} ({name})")),
        })
    }
}

/// The set name of a zip file (`mslug.zip` → `mslug`), `None` for
/// another name.
#[must_use]
pub fn zip_set_name(file_name: &str) -> Option<&str> {
    let n = file_name.len();
    (n > 4 && file_name.is_char_boundary(n - 4) && file_name[n - 4..].eq_ignore_ascii_case(".zip"))
        .then(|| &file_name[..n - 4])
}

/// The title a `romset.xml` gives its folder (Main's `xml_get_altname`:
/// the last `<romset>`'s `altname`, else its `name`); `None` when it
/// gives none or cannot be read.
#[must_use]
pub fn set_file_title(path: &str) -> Option<String> {
    let mut doc = XmlDocument::new();
    if !doc.load_file(path).ok() {
        log::warn!("MiSTer: Neo Geo set file \"{path}\" not read");
        return None;
    }
    // (the last entry: Main overwrites the title at each `<romset>`)
    let mut title = None;
    for_each_romset(doc.root(), &mut |node| {
        if let Some(t) = attr_ci(node, "altname").or_else(|| attr_ci(node, "name")) {
            title = Some(t.to_owned());
        }
        true
    });
    title.filter(|t| !t.is_empty())
}

/// Whether `dir` (a set folder) holds its own `romset.xml`: Main then
/// reads the set from it, but only finds it through a path relative to
/// the core's home folder (`neogeo_romset_tx` prefixes the storage root
/// to an absolute path).
#[must_use]
pub fn has_set_file(dir: &Path) -> bool {
    dir.join(SET_FILE).is_file()
}

/// The ROM set rules of one system's folder scan: the core's home folder
/// and its catalogue, found the first time a folder without its own
/// catalogue needs one.
#[derive(Debug)]
pub struct Scan {
    /// The system's folders, in Main's order.
    folders: Vec<String>,
    /// Main's `HomeDir()`: the first of `folders` that exists.
    home: OnceCell<Option<String>>,
    home_catalogue: OnceCell<Option<Rc<Catalogue>>>,
}

impl Scan {
    /// The scan of a system whose folders are `folders`, in Main's order
    /// (the core's home folder is the first one that exists).
    #[must_use]
    pub fn new(folders: &[String]) -> Self {
        Self {
            folders: folders.to_vec(),
            home: OnceCell::new(),
            home_catalogue: OnceCell::new(),
        }
    }

    /// The rules of the folder `folder` whose entries are `listing`.
    #[must_use]
    pub fn folder<'a>(&'a self, folder: &'a str, listing: &[FileInfo]) -> FolderSets<'a> {
        let mut own = None;
        let mut set_file = None;
        for info in listing.iter().filter(|i| !i.directory) {
            let name = info.path.rsplit('/').next().unwrap_or("");
            if name.eq_ignore_ascii_case(CATALOGUE_FILE) {
                own = Some(info.path.clone());
            } else if name.eq_ignore_ascii_case(SET_FILE) {
                set_file = Some(info.path.clone());
            }
        }
        FolderSets {
            scan: self,
            folder,
            own,
            set_file,
            catalogue: OnceCell::new(),
        }
    }

    /// The core's home folder (a system of one folder: no `stat`).
    fn home(&self) -> Option<&str> {
        self.home
            .get_or_init(|| match self.folders.as_slice() {
                [one] => Some(one.clone()),
                // (`isDirectory`: recorded for the library index)
                all => all
                    .iter()
                    .find(|d| crate::core::utils::file_system_util::is_directory(d))
                    .cloned(),
            })
            .as_deref()
    }

    fn home_catalogue(&self) -> Option<Rc<Catalogue>> {
        self.home_catalogue
            .get_or_init(|| {
                let path = format!("{}/{CATALOGUE_FILE}", self.home()?);
                Catalogue::load(&path).map(Rc::new)
            })
            .clone()
    }
}

/// The ROM set rules of one folder (see [`Scan::folder`]).
#[derive(Debug)]
pub struct FolderSets<'a> {
    scan: &'a Scan,
    folder: &'a str,
    /// The folder's own `romsets.xml`.
    own: Option<String>,
    /// The folder's `romset.xml`.
    set_file: Option<String>,
    catalogue: OnceCell<Option<Rc<Catalogue>>>,
}

impl FolderSets<'_> {
    /// The title the folder's own `romset.xml` gives it: the folder is one
    /// set; `None` when it has none (or it names nothing).
    #[must_use]
    pub fn set_title(&self) -> Option<String> {
        self.set_file.as_deref().and_then(set_file_title)
    }

    /// What the folder's catalogue says of the zip or folder `file_name`
    /// (see [`Catalogue::lookup`]); a zip by its name without `.zip`.
    #[must_use]
    pub fn lookup(&self, file_name: &str, directory: bool) -> Option<SetMatch> {
        let name = if directory {
            file_name
        } else {
            zip_set_name(file_name)?
        };
        let catalogue = self
            .catalogue
            .get_or_init(|| match &self.own {
                // (the home folder's own is the home catalogue, read once)
                Some(path) if self.scan.home() != Some(self.folder) => {
                    Catalogue::load(path).map(Rc::new)
                }
                _ => self.scan.home_catalogue(),
            })
            .as_ref()?;
        catalogue.lookup(name)
    }
}

#[cfg(test)]
mod tests;
