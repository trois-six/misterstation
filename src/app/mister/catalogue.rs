//! `mister::catalogue`: not an ES file (platform layer).
//!
//! The MiSTer systems catalogue: the `es_systems.cfg` of MiSTer cores
//! (`resources/mister/es_systems.cfg`, installed as
//! `~/.emulationstation/es_systems.cfg`), and newer revisions of it the
//! user installs from UPDATES > SYSTEMS CATALOGUE without a MiSTerStation
//! release (`system::update::systems_catalogue`).
//!
//! A catalogue is an ordinary `es_systems.cfg` whose `<systemList>`
//! carries three attributes ES ignores:
//!
//! ```xml
//! <systemList catalogue-format="1" catalogue-revision="3" min-misterstation="0.2.0">
//! ```
//!
//! * `catalogue-format`: what the file means; this MiSTerStation reads
//!   [`FORMAT`] only, so an older MiSTerStation never loads a catalogue
//!   whose meaning changed;
//! * `catalogue-revision`: raised by one for every published change;
//! * `min-misterstation`: the oldest MiSTerStation that runs it (a new
//!   attribute of `<mister>`, a new platform name...).
//!
//! An installed catalogue is kept in `~/.emulationstation/mister-catalogue/`
//! ([`FOLDER`]): [`INSTALLED`], and [`PREVIOUS`], the one it replaced (for
//! RESTORE THE PREVIOUS CATALOGUE). Systems load it ([`config_path`])
//! instead of ES's file when it is usable (its format, its minimum
//! version) and newer than ES's file (the built-in catalogue, its
//! revision; a file without one counts as revision 0). Batocera's
//! `es_systems_custom.cfg` still wins over both, and the
//! `es_systems_*.cfg` overlays apply on top as before. A catalogue that
//! cannot be read never stops the start: ES's file is loaded instead, and
//! the reason is logged.
//!
//! Cost at each load of the systems: one `stat` of [`INSTALLED`] (none
//! while `es_systems_custom.cfg` exists). Only when the file is there:
//! the start of it (4 KB reads up to the end of its `<systemList>` tag,
//! at most [`HEADER_MAX`] bytes) and the start of ES's file; the catalogue is then
//! parsed instead of ES's file, not on top of it.
//!
//! [`validate`] is the check a catalogue passes before it is installed,
//! and the one the shipped catalogue's tests run: the consistency rules of
//! the systems (unique names, ES's required elements, known platforms, a
//! valid `<mister>` whose every extension reaches a slot, MGL parameters
//! Main can match, the archives of a folder listed by one system).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::spec::{DIRECT_EXTENSIONS, LaunchMode, MisterSpec};
use crate::app::platform_id::{PlatformId, get_platform_id_ignore_case};
use crate::app::update_check::release::is_newer;
use crate::core::utils::pugixml::{XmlDocument, XmlNode};

/// The catalogue format this MiSTerStation reads.
pub const FORMAT: u32 = 1;

/// The folder of the installed catalogue, in `~/.emulationstation`.
pub const FOLDER: &str = "mister-catalogue";

/// The installed catalogue, in [`FOLDER`].
pub const INSTALLED: &str = "es_systems.cfg";

/// The catalogue the installed one replaced, in [`FOLDER`].
pub const PREVIOUS: &str = "es_systems.cfg.previous";

/// The published file: `mister-catalogue-<revision>.cfg`, with its
/// `.sha256` beside it.
pub const FILE_PREFIX: &str = "mister-catalogue-";
pub const FILE_SUFFIX: &str = ".cfg";

/// The most read of a catalogue (the shipped one is about 90 KB).
pub const MAX_SIZE: u64 = 4 * 1024 * 1024;

/// The most read to find a file's `<systemList>` tag (the shipped
/// catalogue's opening comment is about 5 KB).
pub const HEADER_MAX: u64 = 64 * 1024;

/// Batocera's file replacing ES's: it wins over every catalogue.
const CUSTOM_FILE: &str = "es_systems_custom.cfg";

/// The catalogue attributes of a `<systemList>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub format: u32,
    pub revision: u32,
    /// The oldest MiSTerStation that runs it (`0.2.0`).
    pub min_version: String,
}

/// Why a catalogue is not used by this MiSTerStation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// Another catalogue format.
    Format(u32),
    /// It needs this MiSTerStation version or a later one.
    Version(String),
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Format(n) => write!(
                f,
                "catalogue format {n}, this MiSTerStation reads format {FORMAT}"
            ),
            Self::Version(v) => write!(f, "it needs MiSTerStation {v} or later"),
        }
    }
}

impl Header {
    /// Whether MiSTerStation `program` (its version) can load it.
    ///
    /// # Errors
    ///
    /// Another format, or a newer MiSTerStation needed.
    pub fn usable(&self, program: &str) -> Result<(), Unusable> {
        if self.format != FORMAT {
            return Err(Unusable::Format(self.format));
        }
        if is_newer(&self.min_version, program) {
            return Err(Unusable::Version(self.min_version.clone()));
        }
        Ok(())
    }
}

/// The attributes of the `<systemList ...>` tag at the start of `text`
/// (after the XML declaration, comments and a doctype), `None` when the
/// text does not start with one (cut short included).
fn root_tag(text: &str) -> Option<&str> {
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    loop {
        rest = rest.trim_start();
        let (open, close) = if rest.starts_with("<?") {
            ("<?", "?>")
        } else if rest.starts_with("<!--") {
            ("<!--", "-->")
        } else if rest.starts_with("<!") {
            ("<!", ">")
        } else {
            break;
        };
        let after = &rest[open.len()..];
        rest = &after[after.find(close)? + close.len()..];
    }
    let tag = rest.strip_prefix("<systemList")?;
    if !tag.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/') {
        return None;
    }
    Some(&tag[..tag.find('>')?])
}

/// The `name="value"` pairs of a tag's attributes (`'` quotes too).
fn attributes(tag: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim();
        let value = rest[eq + 1..].trim_start();
        let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let value = &value[1..];
        let Some(end) = value.find(quote) else {
            break;
        };
        out.push((name, &value[..end]));
        rest = &value[end + 1..];
    }
    out
}

/// The catalogue attributes of the file starting with `text`: `Ok(None)`
/// for an `es_systems.cfg` without them (a user's own file).
///
/// # Errors
///
/// No `<systemList>` tag at the start, or attributes that are not
/// numbers and a version.
pub fn parse_header(text: &str) -> Result<Option<Header>, String> {
    let tag = root_tag(text).ok_or("no <systemList> tag at the start of the file")?;
    let attrs = attributes(tag);
    let attr = |name: &str| attrs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let Some(format) = attr("catalogue-format") else {
        return Ok(None);
    };
    let number = |name: &str, v: Option<&str>| -> Result<u32, String> {
        v.and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{name} is not a positive number"))
    };
    let format = number("catalogue-format", Some(format))?;
    let revision = number("catalogue-revision", attr("catalogue-revision"))?;
    let min_version = attr("min-misterstation")
        .map(str::trim)
        .filter(|v| crate::app::update_check::release::numbers(v).is_some())
        .ok_or("min-misterstation is not a version")?
        .to_owned();
    Ok(Some(Header {
        format,
        revision,
        min_version,
    }))
}

/// [`parse_header`] of the file at `path`, read 4 KB at a time until its
/// `<systemList>` tag ends (the shipped catalogue's is at about 5 KB), at
/// most [`HEADER_MAX`] bytes.
///
/// # Errors
///
/// The file cannot be read, or [`parse_header`]'s.
pub fn read_header(path: &Path) -> Result<Option<Header>, String> {
    const CHUNK: usize = 4096;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity(CHUNK * 2);
    loop {
        let start = data.len();
        data.resize(start + CHUNK, 0);
        let n = file.read(&mut data[start..]).map_err(|e| e.to_string())?;
        data.truncate(start + n);
        let text = String::from_utf8_lossy(&data);
        if n == 0 || data.len() as u64 >= HEADER_MAX || root_tag(&text).is_some() {
            return parse_header(&text);
        }
    }
}

/// Where the systems come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// ES's `es_systems.cfg` (the built-in catalogue, or the user's file).
    BuiltIn,
    /// The installed catalogue.
    Installed,
    /// Batocera's `es_systems_custom.cfg`.
    Custom,
}

/// What [`choose`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The file the systems load.
    pub path: String,
    pub source: Source,
    /// Its revision, when known (`None`: not read, or not a catalogue).
    pub revision: Option<u32>,
    /// The installed catalogue is there but not used: why.
    pub refused: Option<String>,
}

/// The installed catalogue under `user_es`.
#[must_use]
pub fn installed_path(user_es: &Path) -> PathBuf {
    user_es.join(FOLDER).join(INSTALLED)
}

/// The catalogue it replaced.
#[must_use]
pub fn previous_path(user_es: &Path) -> PathBuf {
    user_es.join(FOLDER).join(PREVIOUS)
}

/// Decides which file the systems load: ES's `es_path`
/// (`SystemData::get_config_path(false)`), or the catalogue installed under
/// `user_es` when MiSTerStation `program` can load it and it is newer than
/// `es_path`. `read_es`: also read `es_path`'s revision when no catalogue
/// is installed (the menus; the start does not).
#[must_use]
pub fn choose(user_es: &Path, es_path: &str, program: &str, read_es: bool) -> Choice {
    let builtin = |revision, refused| Choice {
        path: es_path.to_owned(),
        source: Source::BuiltIn,
        revision,
        refused,
    };
    if Path::new(es_path)
        .file_name()
        .is_some_and(|n| n == CUSTOM_FILE)
    {
        return Choice {
            path: es_path.to_owned(),
            source: Source::Custom,
            revision: None,
            refused: None,
        };
    }
    let es_revision = || {
        read_header(Path::new(es_path))
            .ok()
            .flatten()
            .map(|h| h.revision)
    };
    let installed = installed_path(user_es);
    // the one stat of a start without an installed catalogue
    if std::fs::metadata(&installed).is_err() {
        return builtin(if read_es { es_revision() } else { None }, None);
    }
    let header = match read_header(&installed) {
        Ok(Some(h)) => h,
        Ok(None) => return builtin(es_revision(), Some("not a catalogue".to_owned())),
        Err(e) => return builtin(es_revision(), Some(e)),
    };
    if let Err(e) = header.usable(program) {
        return builtin(es_revision(), Some(e.to_string()));
    }
    let es = es_revision();
    if header.revision <= es.unwrap_or(0) {
        return builtin(
            es,
            Some(format!(
                "revision {} is not newer than {es_path}'s",
                header.revision
            )),
        );
    }
    Choice {
        path: installed.to_string_lossy().into_owned(),
        source: Source::Installed,
        revision: Some(header.revision),
        refused: None,
    }
}

/// What the systems loaded last ([`config_path`], [`loaded_fallback`]).
static LOADED: Mutex<Option<Choice>> = Mutex::new(None);

/// The choice the systems were last loaded with (`None` before the
/// first load).
#[must_use]
pub fn loaded() -> Option<Choice> {
    LOADED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// `SystemData::load_config`'s file: ES's `es_path`, or the installed
/// catalogue ([`choose`]), logged.
#[must_use]
pub fn config_path(es_path: &str) -> String {
    let user_es = crate::core::paths::user_es();
    let choice = choose(
        Path::new(&user_es),
        es_path,
        crate::app::update_check::PROGRAM_VERSION,
        false,
    );
    match (&choice.source, &choice.refused) {
        (Source::Installed, _) => log::info!(
            "MiSTer: systems catalogue revision {} (installed)",
            choice.revision.unwrap_or(0)
        ),
        (_, Some(why)) => log::warn!(
            "MiSTer: the installed systems catalogue is not used ({why}): loading {es_path}"
        ),
        _ => {}
    }
    let path = choice.path.clone();
    *LOADED.lock().unwrap_or_else(PoisonError::into_inner) = Some(choice);
    path
}

/// The installed catalogue at `path` could not be parsed: the systems
/// load ES's `es_path` instead.
pub fn loaded_fallback(path: &str, es_path: &str) {
    log::warn!("MiSTer: the installed systems catalogue {path} cannot be read: loading {es_path}");
    *LOADED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Choice {
        path: es_path.to_owned(),
        source: Source::BuiltIn,
        revision: None,
        refused: Some("it cannot be read".to_owned()),
    });
}

// ---------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------

/// A valid catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// `None` for an `es_systems.cfg` without the catalogue attributes.
    pub header: Option<Header>,
    /// Its systems' names, in order.
    pub names: Vec<String>,
}

/// The most errors [`validate`] reports.
const MAX_ERRORS: usize = 8;

/// The core folders the distributions install to.
const CORE_ROOTS: [&str; 6] = [
    "_Console/",
    "_Computer/",
    "_Other/",
    "_Arcade/",
    "_Utility/",
    "_Custom Cores/",
];

/// An archive's extension (lowercase): `.zip`, `.7z`, `.gz`.
fn is_archive(ext: &str) -> bool {
    [".zip", ".7z", ".gz"].contains(&ext)
}

/// A system as the folder check sees it.
struct Scanned {
    name: String,
    /// It lists archives.
    zips: bool,
    /// Its extensions, lowercase.
    exts: Vec<String>,
}

/// Checks the catalogue `xml`: the whole file parses, its root is
/// `<systemList>` (with valid catalogue attributes when it has them) and
/// every system passes the catalogue's rules (see the module
/// documentation).
///
/// # Errors
///
/// The first problems found (at most [`MAX_ERRORS`]), one per line.
pub fn validate(xml: &str) -> Result<Summary, String> {
    let header = parse_header(xml)?;
    let mut doc = XmlDocument::new();
    let parsed = doc.load_string(xml);
    if !parsed.ok() {
        return Err(format!("not valid XML: {}", parsed.description()));
    }
    let list = doc
        .child("systemList")
        .ok_or("the root is not <systemList>")?;
    let mut errors = Vec::new();
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    // folder (lowercase) -> systems whose <path> it is, and systems
    // borrowing it on the merged drives
    let mut folders: HashMap<String, (Vec<Scanned>, Vec<Scanned>)> = HashMap::new();
    let mut specs = HashMap::new();
    for sys in list.children_named("system") {
        let name = sys.child("name").map_or("", |n| n.text().get()).to_owned();
        if !seen.insert(name.clone()) {
            errors.push(format!("{name}: a second system of this name"));
            continue;
        }
        names.push(name.clone());
        let before = errors.len();
        let Some(spec) = check_system(sys, &name, &mut errors) else {
            continue;
        };
        if errors.len() > before {
            continue;
        }
        let child = |t: &str| sys.child(t).map_or("", |n| n.text().get()).to_owned();
        let exts: Vec<String> = child("extension")
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        let zips = exts.iter().any(|e| is_archive(e));
        let own = child("path")
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let scanned = || Scanned {
            name: name.clone(),
            zips,
            exts: exts.clone(),
        };
        folders.entry(own.clone()).or_default().0.push(scanned());
        for f in &spec.folders {
            let f = f.to_ascii_lowercase();
            if f != own {
                folders.entry(f).or_default().1.push(scanned());
            }
        }
        specs.insert(name, spec);
    }
    let mut folder_names: Vec<&String> = folders.keys().collect();
    folder_names.sort();
    for folder in folder_names {
        check_folder(folder, &folders[folder], &specs, &mut errors);
    }
    if names.is_empty() {
        errors.push("no system".to_owned());
    }
    if errors.is_empty() {
        Ok(Summary { header, names })
    } else {
        errors.truncate(MAX_ERRORS);
        Err(errors.join("\n"))
    }
}

/// The rules of one system; its `<mister>` when it is readable.
fn check_system(sys: XmlNode<'_>, name: &str, errors: &mut Vec<String>) -> Option<MisterSpec> {
    let child = |t: &str| sys.child(t).map_or("", |n| n.text().get()).to_owned();
    // what ES's SystemData::loadSystem needs, and the theme and scrapers
    for t in [
        "name",
        "fullname",
        "path",
        "extension",
        "command",
        "platform",
        "theme",
    ] {
        if child(t).trim().is_empty() {
            errors.push(format!("{name}: empty <{t}>"));
        }
    }
    // an unknown platform is logged at every start
    for platform in child("platform")
        .split([' ', ','])
        .filter(|p| !p.is_empty())
    {
        if get_platform_id_ignore_case(platform) == PlatformId::PlatformUnknown {
            errors.push(format!("{name}: unknown platform {platform}"));
        }
    }
    let spec = match MisterSpec::from_system_node(sys) {
        Ok(Some(spec)) => spec,
        Ok(None) => {
            errors.push(format!("{name}: no <mister>"));
            return None;
        }
        Err(e) => {
            errors.push(format!("{name}: {e}"));
            return None;
        }
    };
    let extensions = child("extension");
    let listed: Vec<String> = extensions
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    for ext in &listed {
        if ext == ".zip" {
            // a zip goes through a member or is unpacked: never where the
            // core's ROM sets are zips
            if spec.mode != LaunchMode::Mgl || spec.lists_romsets() {
                errors.push(format!("{name}: .zip on a system that cannot unpack it"));
            }
            continue;
        }
        if ext == ".7z" || ext == ".gz" {
            if !listed.iter().any(|e| e == ".zip") {
                errors.push(format!("{name}: {ext} without .zip"));
            }
            continue;
        }
        let rom = PathBuf::from(format!("/media/fat/games/x/game{ext}"));
        if let Err(e) = spec.plan_on(&rom, super::mgl::PathStyle::Absolute, None) {
            errors.push(format!("{name}: {ext} reaches no slot ({e})"));
        }
    }
    if spec.mode == LaunchMode::Direct {
        return Some(spec);
    }
    check_mgl_parameters(&spec, &child("path"), errors);
    if listed.iter().any(|e| is_archive(e)) {
        check_archives(&spec, &listed, errors);
    }
    Some(spec)
}

/// The MGL parameters of an MGL system: cores under the distributions'
/// folders and without `.rbf`, the games folder first in `folder=`, slot
/// indexes Main can match (one digit), delays of a few seconds, lowercase
/// extensions, none claimed twice by the system's slots.
fn check_mgl_parameters(spec: &MisterSpec, path: &str, errors: &mut Vec<String>) {
    let name = &spec.system;
    let rbfs = spec
        .rbf
        .iter()
        .chain(spec.cores.iter().map(|c| &c.rbf))
        .chain(spec.slots.iter().filter_map(|s| s.rbf.as_ref()));
    for rbf in rbfs {
        let ext = Path::new(rbf).extension();
        if !CORE_ROOTS.iter().any(|r| rbf.starts_with(r))
            || ext.is_some_and(|e| e.eq_ignore_ascii_case("rbf"))
        {
            errors.push(format!("{name}: core {rbf}"));
        }
    }
    let own = path.rsplit('/').next().unwrap_or("");
    if !spec
        .folders
        .first()
        .is_some_and(|f| f.eq_ignore_ascii_case(own))
    {
        errors.push(format!("{name}: folder= does not start with {own}"));
    }
    let mut seen = HashSet::new();
    let own_slots = spec.slots.iter().map(|s| (s, true));
    let core_slots = spec.cores.iter().flat_map(|c| &c.slots).map(|s| (s, false));
    for (slot, own_slot) in own_slots.chain(core_slots) {
        if slot.index > 9 {
            errors.push(format!("{name}: slot index {}", slot.index));
        }
        if !(1..=3).contains(&slot.delay) {
            errors.push(format!("{name}: slot delay {}", slot.delay));
        }
        if slot.extensions.is_empty() {
            errors.push(format!("{name}: a slot with no extension"));
        }
        for ext in &slot.extensions {
            if !ext.starts_with('.') || ext.len() < 2 || *ext != ext.to_ascii_lowercase() {
                errors.push(format!("{name}: slot extension {ext}"));
            }
            // the cores' own slots may repeat the system's
            if own_slot && !seen.insert(ext.clone()) {
                errors.push(format!("{name}: {ext} claimed by two slots"));
            }
        }
    }
}

/// A system listing archives: each of its other extensions has a slot of
/// its own (a game in a zip never reaches the default slot), and what it
/// unpacks it lists.
fn check_archives(spec: &MisterSpec, listed: &[String], errors: &mut Vec<String>) {
    let unpack = &super::unpack::DISC_ENTRY_EXTENSIONS;
    let name = &spec.system;
    for ext in listed.iter().filter(|e| !is_archive(e)) {
        let game = format!("game{ext}");
        if !(spec.has_slot_for(&game)
            || spec.mounts(&game, unpack)
            || DIRECT_EXTENSIONS.contains(&ext.as_str()))
        {
            errors.push(format!("{name}: {ext} has no slot of its own"));
        }
    }
    for ext in unpack {
        if spec.mounts(&format!("game{ext}"), unpack) && !listed.iter().any(|e| e == ext) {
            errors.push(format!("{name}: unpacks {ext} but does not list it"));
        }
    }
}

/// The archives of a folder: zips are opaque to the folder scan, so one
/// system whose `<path>` it is lists them, and that system (else the first
/// borrowing the folder that lists zips) launches every other scanner's
/// cartridges from a zip.
fn check_folder(
    folder: &str,
    (own, borrowed): &(Vec<Scanned>, Vec<Scanned>),
    specs: &HashMap<String, MisterSpec>,
    errors: &mut Vec<String>,
) {
    let unpack = &super::unpack::DISC_ENTRY_EXTENSIONS;
    let listing: Vec<&str> = own
        .iter()
        .filter(|s| s.zips)
        .map(|s| s.name.as_str())
        .collect();
    if listing.len() > 1 {
        errors.push(format!(
            "{folder}: archives listed by {}",
            listing.join(", ")
        ));
        return;
    }
    let Some(owner) = listing
        .first()
        .copied()
        .or_else(|| borrowed.iter().find(|s| s.zips).map(|s| s.name.as_str()))
    else {
        return;
    };
    let spec = &specs[owner];
    for other in own.iter().chain(borrowed) {
        // (an MGL is loaded as it is, never from a zip)
        for ext in other.exts.iter().filter(|e| !is_archive(e) && *e != ".mgl") {
            let game = format!("game{ext}");
            // a disc of another system is not unpacked here
            if unpack.contains(&ext.as_str()) && !spec.mounts(&game, unpack) {
                continue;
            }
            if !spec.has_slot_for(&game) {
                errors.push(format!(
                    "{folder}: {owner} cannot launch {}'s {ext} from a zip",
                    other.name
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests;
