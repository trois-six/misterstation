//! `mister::favorites`: not an ES file (MiSTer platform layer).
//!
//! Main_MiSTer's favorites, the `_@Favorites` folder at Main's root, shared
//! both ways with ES's favorite flag, as Degauss does (see
//! `docs/porting/mister-mgl.md`):
//!
//! * favoriting a game of a MiSTer system ([`favorite_changed`]: ES's
//!   favorite action, the game menu, the metadata editor, the web API)
//!   writes the entry MiSTer's favorites script writes (Main itself never
//!   writes the folder, its Cores menu only lists it), in the folder or
//!   in one of its `_` folders (Degauss's choice of a place, asked by
//!   `guis::gui_mister_favorite` when the folder has some, [`places`]):
//!   an MGL for a game
//!   started through an MGL (the one a launch would write, without the
//!   per-game choices, its path absolute), a symbolic link for a file Main
//!   loads itself (`.mra`, `.mgl`, `.rbf`), plus the `cores` link an `.mra`
//!   there needs when there is none (Main looks for an arcade core in
//!   `<the MRA's first _ folder>/cores`). Un-favoriting the game removes
//!   the entries naming it, whoever wrote them; nothing else of the folder
//!   is ever touched (other entries, folders, the `cores` link);
//! * at load ([`apply_main_favorites`]), the games Main's entries name are
//!   favorites (a game two systems list, such as a Neo Geo set under AES
//!   and MVS, is left unmarked, as Degauss does), and the entries listed
//!   by a system of the favorites folder (the shipped `misterfavorites`)
//!   show their game's name and artwork.
//!
//! What an entry names ([`scan`]): a link, its target; an MGL, the
//! `<file>` items Main would load, their paths resolved as Main resolves
//! them (absolute, `root="games"`, else relative to the core's games
//! folder), a zip's member naming the zip. Paths are compared without
//! ASCII case: the SD card's file systems ignore it.
//!
//! Nothing runs outside MiSTer mode; with no favorites folder, the load
//! costs one failed `opendir`.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::core_browser;
use super::cores;
use super::game_drives::{self, Layout, is_within};
use super::launcher::{self, GameChoice};
use super::mgl::PathStyle;
use super::spec::{LaunchPlan, MisterSpec};
use super::{MisterError, Result};
use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::meta_data::{MetaDataList, MetaDataType};
use crate::app::system_data::{SystemData, SystemDataRef};
use crate::core::utils::pugixml::{XmlDocument, XmlNode};

/// Main's favorites folder, at Main's root.
pub const FOLDER: &str = "_@Favorites";

/// The link to the arcade cores an `.mra` of the favorites folder needs.
pub const CORES_LINK: &str = "cores";

/// The files Main's Cores menu lists (`pFileExt = "RBFMRAMGL"`).
const ENTRY_EXTENSIONS: [&str; 3] = ["mgl", "mra", "rbf"];

/// Main's root (`getRootDir()`): the USB drive when Main's storage is USB
/// (`game_drives::main_root_usb`), else the SD card.
#[must_use]
pub fn main_root(layout: &Layout) -> PathBuf {
    match game_drives::main_root_usb(layout, &layout.read_mounts()) {
        Some(mount) => layout.map(&mount),
        None => layout.fat.clone(),
    }
}

/// One entry of Main's favorites folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The MGL or link, in the favorites folder or one of its `_` folders.
    pub file: PathBuf,
    /// The files it names, in Main's load order (normalized, absolute).
    pub games: Vec<String>,
}

impl Entry {
    /// Whether the entry names `game` (a file, or a zip whose member it
    /// names), compared without ASCII case.
    #[must_use]
    pub fn names(&self, game: &str) -> bool {
        self.games.iter().any(|g| same_or_inside(g, game))
    }
}

/// Whether `path` is `game` or inside it, without ASCII case.
fn same_or_inside(path: &str, game: &str) -> bool {
    let game = game.trim_end_matches('/');
    let (p, g) = (path.as_bytes(), game.as_bytes());
    !g.is_empty()
        && p.len() >= g.len()
        && p[..g.len()].eq_ignore_ascii_case(g)
        && (p.len() == g.len() || p[g.len()] == b'/')
}

/// `path` without `.`, `..` and repeated `/` (a `..` above the root stays
/// at the root, as the kernel resolves it).
#[must_use]
pub fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let mut out = String::with_capacity(path.len());
    for part in parts {
        out.push('/');
        out.push_str(part);
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

fn has_ext(name: &str, ext: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(stem, e)| !stem.is_empty() && e.eq_ignore_ascii_case(ext))
}

/// The entries of the favorites folder `folder`, as Main's Cores menu
/// lists them (the folder and its `_` folders, `.mgl`/`.mra`/`.rbf` files
/// and links, no hidden entry, no menu core), sorted by name in each
/// folder. Empty when the folder is missing. `main_root`: where an MGL's
/// paths are resolved.
#[must_use]
pub fn scan(folder: &Path, main_root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    scan_into(folder, main_root, &mut out);
    out
}

fn scan_into(dir: &Path, main_root: &Path, out: &mut Vec<Entry>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut listed: Vec<(String, fs::FileType)> = read
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.file_type().ok()?)))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, kind) in listed {
        let path = dir.join(&name);
        if kind.is_dir() {
            if core_browser::lists_folder(&name) {
                scan_into(&path, main_root, out);
            }
            continue;
        }
        if !ENTRY_EXTENSIONS.iter().any(|e| has_ext(&name, e)) || !core_browser::lists_file(&name) {
            continue;
        }
        let games = if kind.is_symlink() {
            fs::read_link(&path)
                .map(|target| vec![link_target(dir, &target)])
                .unwrap_or_default()
        } else if has_ext(&name, "mgl") {
            fs::read(&path)
                .map(|xml| mgl_games(&String::from_utf8_lossy(&xml), main_root))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        out.push(Entry { file: path, games });
    }
}

/// A link's target, absolute (a relative one is relative to the link's
/// folder).
fn link_target(dir: &Path, target: &Path) -> String {
    let target = target.to_string_lossy();
    if target.starts_with('/') {
        normalize(&target)
    } else {
        normalize(&format!("{}/{target}", dir.display()))
    }
}

/// The paths of the `<file>` items Main loads from the MGL `xml`
/// (`scan_mgl`: an item needs `delay`, a `type` of `f` or `s`, `index` and
/// `path`; names compared without case), resolved as Main resolves them:
/// an absolute path as it is, `root="games"` under Main's games folder
/// (`mgl_games_path`; another `root` drops the item), else relative to the
/// core's games folder (`HomeDir()`: `games/<core>`, the core's name being
/// its `<setname>` unless `same_dir="1"`, else its `<rbf>` file name).
#[must_use]
pub fn mgl_games(xml: &str, main_root: &Path) -> Vec<String> {
    let mut doc = XmlDocument::new();
    if !doc.load_string(xml).ok() {
        return Vec::new();
    }
    let Some(desc) = doc
        .children()
        .find(|n| n.name().eq_ignore_ascii_case("mistergamedescription"))
    else {
        return Vec::new();
    };
    let attr = |node: XmlNode<'_>, name: &str| {
        node.attributes()
            .find(|a| a.name().eq_ignore_ascii_case(name))
            .map(|a| a.value().to_owned())
    };
    let child = |name: &str| {
        desc.children()
            .find(|n| n.name().eq_ignore_ascii_case(name))
    };
    let rbf = child("rbf").map(|n| n.child_value().trim().to_owned());
    let setname = child("setname")
        .filter(|n| attr(*n, "same_dir").as_deref() != Some("1"))
        .map(|n| n.child_value().trim().to_owned())
        .filter(|s| !s.is_empty());
    let core = setname.or_else(|| {
        rbf.as_deref()
            .map(|r| r.rsplit('/').next().unwrap_or(r).to_owned())
    });
    let root = main_root.to_string_lossy();
    let root = root.trim_end_matches('/');
    let mut out = Vec::new();
    for item in desc
        .children()
        .filter(|n| n.name().eq_ignore_ascii_case("file"))
    {
        let valid = attr(item, "delay").is_some()
            && attr(item, "index").is_some()
            && attr(item, "type").is_some_and(|t| super::mgl::LoadType::parse(&t).is_some());
        let Some(path) = attr(item, "path").filter(|_| valid) else {
            continue;
        };
        let full = match attr(item, "root") {
            Some(r) if !r.eq_ignore_ascii_case("games") => continue,
            Some(_) => format!("{root}/games/{}", path.trim_start_matches('/')),
            None if path.starts_with('/') => path,
            None => match &core {
                Some(core) => format!("{root}/games/{core}/{path}"),
                None => continue,
            },
        };
        out.push(normalize(&full));
    }
    out
}

/// What favoriting a game writes in the favorites folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewEntry {
    /// An MGL named `name` (before an unused name is found).
    Mgl { name: String, xml: String },
    /// A link named `name` to `target`, and the `cores` link to `cores`
    /// for an `.mra`.
    Link {
        name: String,
        target: PathBuf,
        cores: Option<PathBuf>,
    },
}

/// The entry Main's favorites script would write for `game` of the system
/// `spec`: the launch's MGL ([`launcher::plan_with`] without the per-game
/// choices, absolute paths), or a link to a file Main loads itself.
///
/// # Errors
///
/// The game has no MGL equivalent: an archive MiSTerStation extracts
/// before the launch (a 7z, a gzip, a zip Main cannot load from), or a
/// game being extracted for a launch.
pub fn new_entry(spec: &MisterSpec, game: &Path, main_root: &Path) -> Result<NewEntry> {
    if super::unpack::ram::entry_for(game).is_some() {
        return Err(MisterError::InvalidMgl(format!(
            "\"{}\" is extracted when it is launched",
            game.display()
        )));
    }
    match launcher::plan_with(
        spec,
        game,
        PathStyle::Absolute,
        &GameChoice::default(),
        None,
    )? {
        LaunchPlan::Direct(target) => {
            let name = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let cores = has_ext(&name, "mra")
                .then(|| cores::arcade_root(&target, main_root).join(CORES_LINK));
            Ok(NewEntry::Link {
                name,
                target,
                cores,
            })
        }
        LaunchPlan::Mgl(mgl) => Ok(NewEntry::Mgl {
            name: launcher::mgl_file_name(game),
            xml: mgl.to_xml()?,
        }),
    }
}

/// The `_` folders of the favorites folder `folder` a new favorite may go
/// to besides `folder` itself (Degauss's choice of a place): its first
/// level only, sorted by name; not hidden, not the `cores` link. Empty
/// without the folder or `_` folders (one listing).
#[must_use]
pub fn places(folder: &Path) -> Vec<String> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut places: Vec<String> = read
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| core_browser::lists_folder(name))
        .collect();
    places.sort();
    places
}

/// `name` in `folder` when nothing has it, else `<stem> (2).<ext>`,
/// `(3)`... (Degauss asks for another name; Main shows the file's).
fn unused_name(folder: &Path, name: &str) -> PathBuf {
    let taken = |p: &Path| fs::symlink_metadata(p).is_ok();
    let first = folder.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    // a folder holds fewer than `u32::MAX` names: one of these is free
    (2..=u32::MAX)
        .map(|n| folder.join(format!("{stem} ({n}){ext}")))
        .find(|p| !taken(p))
        .expect("an unused name")
}

/// Favorites `game` of the system `spec` in Main's favorites folder
/// `folder` (created when missing), or in its `_` folder `place` (one of
/// [`places`], made when gone): its entry ([`new_entry`]) under an unused
/// name, plus the `cores` link for an `.mra` when `folder` has none (Main
/// looks for it in the link's first `_` folder: `folder`, whatever the
/// place). `Ok(None)`: an entry of `folder` already names the game.
///
/// # Errors
///
/// No MGL equivalent ([`new_entry`]), `place` is not a `_` folder's name,
/// or the folder cannot be written.
pub fn add(
    folder: &Path,
    place: Option<&str>,
    main_root: &Path,
    spec: &MisterSpec,
    game: &Path,
) -> Result<Option<PathBuf>> {
    if let Some(place) = place
        && (!core_browser::lists_folder(place) || place.contains('/'))
    {
        return Err(MisterError::InvalidMgl(format!(
            "\"{place}\" is not a folder of {FOLDER}"
        )));
    }
    let text = game.to_string_lossy();
    if scan(folder, main_root).iter().any(|e| e.names(&text)) {
        return Ok(None);
    }
    let entry = new_entry(spec, game, main_root)?;
    let dir = place.map_or_else(|| folder.to_path_buf(), |p| folder.join(p));
    for d in [folder, &dir] {
        match fs::create_dir(d) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(MisterError::io(format!("create {}", d.display()), e)),
        }
    }
    match entry {
        NewEntry::Mgl { name, xml } => {
            let file = unused_name(&dir, &name);
            crate::core::utils::file_system_util::write_file_atomic(
                &file.to_string_lossy(),
                xml.as_bytes(),
            )
            .map_err(|e| MisterError::io(format!("write {}", file.display()), e))?;
            Ok(Some(file))
        }
        NewEntry::Link {
            name,
            target,
            cores,
        } => {
            let file = unused_name(&dir, &name);
            std::os::unix::fs::symlink(&target, &file)
                .map_err(|e| MisterError::io(format!("link {}", file.display()), e))?;
            let link = folder.join(CORES_LINK);
            if let Some(cores) = cores
                && fs::symlink_metadata(&link).is_err()
                && let Err(e) = std::os::unix::fs::symlink(&cores, &link)
            {
                log::warn!("MiSTer: cannot link {}: {e}", link.display());
            }
            Ok(Some(file))
        }
    }
}

/// Un-favorites `game`: removes the entries of `folder` naming it (never a
/// folder, never another entry, never the `cores` link). Returns the
/// removed entries.
#[must_use]
pub fn remove(folder: &Path, main_root: &Path, game: &str) -> Vec<PathBuf> {
    scan(folder, main_root)
        .into_iter()
        .filter(|e| e.names(game))
        .filter_map(|e| match fs::remove_file(&e.file) {
            Ok(()) => Some(e.file),
            Err(err) => {
                log::warn!("MiSTer: cannot remove {}: {err}", e.file.display());
                None
            }
        })
        .collect()
}

/// ES's favorite flag of `game` changed (the favorite action, the game
/// menu, the metadata editor, the web API): Main's favorites follow, in
/// MiSTer mode, for a game of a MiSTer system outside the favorites
/// folder (an entry of the folder itself is one of Main's favorites). A
/// new entry goes to the folder itself; [`favorite_changed_in`] for one of
/// its `_` folders.
pub fn favorite_changed(game: &FileDataRef) {
    favorite_changed_in(game, None);
}

/// [`favorite_changed`], a new entry going to the `_` folder `place` of
/// the favorites folder (one of [`places_to_offer`]), or to the folder
/// itself with `None`.
pub fn favorite_changed_in(game: &FileDataRef, place: Option<&str>) {
    if !super::framebuffer::is_mister() {
        return;
    }
    sync_favorite(game, &main_root(&Layout::current()), place);
}

/// The places to offer for favoriting `game` (its flag just set), besides
/// the favorites folder itself: the folder's `_` folders ([`places`]),
/// when a new entry is to be written (MiSTer mode, a game of a MiSTer
/// system outside the folder, no entry naming it, an MGL equivalent).
/// Empty: no question, [`favorite_changed`] writes to the folder. One
/// listing of the folder, then, with `_` folders, its scan and the entry.
#[must_use]
pub fn places_to_offer(game: &FileDataRef) -> Vec<String> {
    if !super::framebuffer::is_mister() {
        return Vec::new();
    }
    places_for(game, &main_root(&Layout::current()))
}

/// [`places_to_offer`] with Main's root `main_root`.
pub(crate) fn places_for(game: &FileDataRef, main_root: &Path) -> Vec<String> {
    if game.get_type() != FileType::Game || game.metadata.borrow().get("favorite") != "true" {
        return Vec::new();
    }
    let system = game.get_system();
    let Some(spec) = system.get_system_env_data().mister.clone() else {
        return Vec::new();
    };
    let folder = main_root.join(FOLDER);
    let path = game.get_path();
    if is_within(path, &folder.to_string_lossy()) {
        return Vec::new();
    }
    let places = places(&folder);
    if places.is_empty()
        || scan(&folder, main_root).iter().any(|e| e.names(path))
        || new_entry(&spec, Path::new(path), main_root).is_err()
    {
        return Vec::new();
    }
    places
}

/// [`favorite_changed_in`] with Main's root `main_root`.
pub(crate) fn sync_favorite(game: &FileDataRef, main_root: &Path, place: Option<&str>) {
    if game.get_type() != FileType::Game {
        return;
    }
    let system = game.get_system();
    let Some(spec) = system.get_system_env_data().mister.clone() else {
        return;
    };
    let folder = main_root.join(FOLDER);
    let path = game.get_path();
    if is_within(path, &folder.to_string_lossy()) {
        return;
    }
    if game.metadata.borrow().get("favorite") == "true" {
        match add(&folder, place, main_root, &spec, Path::new(path)) {
            Ok(Some(file)) => log::info!("MiSTer: favorite {path} written: {}", file.display()),
            Ok(None) => {}
            Err(e) => log::warn!("MiSTer: {path} is a favorite of MiSTerStation only: {e}"),
        }
    } else {
        for file in remove(&folder, main_root, path) {
            log::info!("MiSTer: favorite {path} removed: {}", file.display());
        }
    }
}

/// At load, once the systems are read: the games Main's favorites name are
/// favorites, and the favorites folder's entries show their games (in
/// MiSTer mode, when a system is a MiSTer one).
pub fn apply_main_favorites(systems: &[SystemDataRef]) {
    if !super::framebuffer::is_mister()
        || !systems
            .iter()
            .any(|s| s.get_system_env_data().mister.is_some())
    {
        return;
    }
    apply_from(&main_root(&Layout::current()), systems);
}

/// [`apply_main_favorites`] with Main's root `main_root`.
pub(crate) fn apply_from(main_root: &Path, systems: &[SystemDataRef]) {
    let folder = main_root.join(FOLDER);
    let entries = scan(&folder, main_root);
    if entries.is_empty() {
        return;
    }
    let folder_text = folder.to_string_lossy();
    let (lists, others): (Vec<&SystemDataRef>, Vec<&SystemDataRef>) = systems
        .iter()
        .filter(|s| s.is_game_system() && !s.is_collection())
        .partition(|s| is_within(s.get_start_path(), &folder_text));
    // entry file -> the game it names
    let mut shown: HashMap<String, FileDataRef> = HashMap::new();
    let mut marked = 0usize;
    for entry in &entries {
        // the first of its files a system lists
        let Some(found) = entry.games.iter().find_map(|game| {
            let found: Vec<FileDataRef> =
                others.iter().filter_map(|s| find_game(s, game)).collect();
            (!found.is_empty()).then_some(found)
        }) else {
            continue;
        };
        if let [game] = found.as_slice() {
            if game.metadata.borrow().get("favorite") != "true" {
                set_quietly(game, &[("favorite", "true")]);
                marked += 1;
            }
        } else {
            log::info!(
                "MiSTer: favorite {} names a game of {} systems: not marked",
                entry.file.display(),
                found.len()
            );
        }
        shown.insert(entry.file.to_string_lossy().into_owned(), found[0].clone());
    }
    let mut named = 0usize;
    for system in lists {
        named += show_games(system.get_root_folder(), &shown);
    }
    log::info!(
        "MiSTer: {} favorites of Main, {marked} games marked, {named} shown as their games",
        entries.len()
    );
}

/// The game of `system` at `path` (one of its folders' file, or the zip
/// holding it), compared without ASCII case; a game of a merged folder
/// is the one the system lists under the same place.
fn find_game(system: &SystemData, path: &str) -> Option<FileDataRef> {
    for root in system.get_system_env_data().storage_roots() {
        let root = root.trim_end_matches('/');
        if !same_or_inside(path, root) {
            continue;
        }
        let mut node = system.get_root_folder().clone();
        for part in path[root.len()..].split('/').filter(|p| !p.is_empty()) {
            let exact = node.get_children_by_filename().get(part).cloned();
            let next = exact.or_else(|| {
                node.get_children()
                    .iter()
                    .find(|f| {
                        let path = f.get_path();
                        path.rsplit('/')
                            .next()
                            .is_some_and(|name| name.eq_ignore_ascii_case(part))
                    })
                    .cloned()
            });
            let Some(next) = next else {
                break;
            };
            if next.get_type() == FileType::Game {
                return Some(next);
            }
            node = next;
        }
    }
    None
}

/// The metadata a favorite shows of its game: what a list or a theme
/// shows (name, description, media, rating...), not the favorite's own
/// state (favorite, hidden, kid game, play count, last played).
fn shown_key(key: &str, r#type: MetaDataType, sparse: bool) -> bool {
    if sparse {
        r#type == MetaDataType::MdPath && !matches!(key, "parent" | "defaultversion")
    } else {
        !matches!(
            key,
            "favorite" | "hidden" | "kidgame" | "playcount" | "lastplayed"
        )
    }
}

/// Gives the entries under `folder` the shown metadata of the games they
/// name (`shown`: entry path → game), quietly (nothing to save); returns
/// how many.
fn show_games(folder: &FileData, shown: &HashMap<String, FileDataRef>) -> usize {
    let mut count = 0;
    for child in folder.get_children().iter() {
        match child.get_type() {
            FileType::Folder => count += show_games(child, shown),
            FileType::Game => {
                if let Some(game) = shown.get(child.get_path()) {
                    let values = shown_values(&game.metadata.borrow());
                    let values: Vec<(&str, &str)> =
                        values.iter().map(|(k, v)| (*k, v.as_str())).collect();
                    set_quietly(child, &values);
                    count += 1;
                }
            }
            FileType::Placeholder => {}
        }
    }
    count
}

/// The shown metadata ([`shown_key`]) of `md` that is set.
fn shown_values(md: &MetaDataList) -> Vec<(&'static str, String)> {
    let plain = md.get_mdd().iter().map(|d| (d, false));
    let sparse = md.get_sparse_mdd().iter().map(|d| (*d, true));
    plain
        .chain(sparse)
        .filter(|(d, sparse)| shown_key(d.key, d.r#type, *sparse))
        .filter_map(|(d, _)| md.get_opt(d.key).map(|v| (d.key, v.to_owned())))
        .collect()
}

/// Sets `values` of `file`'s metadata without marking it changed (what
/// Main's favorites give is not the gamelist's), keeping its system's
/// filter index up to date.
fn set_quietly(file: &FileDataRef, values: &[(&str, &str)]) {
    let system = file.get_system();
    let index = system.get_index();
    index.borrow_mut().remove_from_index(file);
    {
        let mut md = file.metadata.borrow_mut();
        let was_changed = md.was_changed();
        for (key, value) in values {
            md.set_str(key, value);
        }
        if !was_changed {
            md.reset_changed_flag();
        }
    }
    index.borrow_mut().add_to_index(file);
}

#[cfg(test)]
mod tests;
