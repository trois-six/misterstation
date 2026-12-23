//! Personal Home folders: not an ES file, re-implemented from the behaviour
//! of Degauss's Personal Home (its README; Degauss's code is not used).
//!
//! ES's home is the system view. With PERSONAL HOME on (`PersonalHome`, off
//! by default), it can also hold **personal folders**: lists the user fills
//! with shortcuts to games, systems, collections and library folders, in
//! sub-folders if wanted ([`MAX_DEPTH`] levels), and EDIT HOME
//! (`guis::gui_edit_home`) chooses the order of the system view and what it
//! shows. Only the organisation is stored, in one file of its own
//! ([`path`]): no game, gamelist or collection is changed, and removing a
//! folder removes nothing else.
//!
//! How it is shown: each personal folder is a collection-like system, made
//! by [`apply`] at the end of `update_systems_list`, whose list keeps the
//! user's order. A game is a collection entry; a system or a library folder
//! is a folder entry with a `home:` path ([`open_target`]) that opens the
//! list it names; Back from there returns to the entry it was opened from.
//! A target that no longer exists stays saved, shown as not available.
//!
//! Cost: off, one settings read each time the system list is made (no file
//! read). On, one small file read at start, the targets looked up in the
//! loaded lists by path.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::app::file_data::{self, FileData, FileDataRef, FileType};
use crate::app::gamelist;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::{self, SystemData, SystemDataRef, SystemEnvironmentData};
use crate::app::user_logos;
use crate::app::views::view_controller;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::tr;
use crate::core::utils::file_system_util;
use crate::core::utils::xml_writer::{Document, Element};
use crate::core::{paths, settings, window};

/// The setting turning it on.
pub const SETTING: &str = "PersonalHome";

/// The levels of folders (Degauss's).
pub const MAX_DEPTH: usize = 3;

/// The path of the entries naming a target that is not a game.
const TARGET_PREFIX: &str = "home:";
/// `/` in those paths (the unit separator, in no file name).
const SLASH: &str = "\u{1f}";

/// The file of the organisation.
#[must_use]
pub fn path() -> String {
    paths::user_es() + "/personal_home.xml"
}

/// The path of a target's entry. Its slashes are kept as [`SLASH`]: a folder
/// knows its children by file name, two targets may end the same.
fn target_path(kind: &str, target: &Target) -> String {
    format!("{TARGET_PREFIX}{kind}/{}{}", target.system, target.path).replace('/', SLASH)
}

/// What a shortcut opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Game,
    /// A system or a collection.
    System,
    /// A folder of a system's list.
    Library,
}

/// A shortcut.
#[derive(Debug, Clone)]
pub struct Target {
    pub kind: TargetKind,
    pub system: String,
    /// Empty for a system.
    pub path: String,
    /// The name it had when added, shown while it does not exist.
    pub label: String,
}

impl PartialEq for Target {
    /// The same target, whatever its name was.
    fn eq(&self, other: &Self) -> bool {
        (self.kind, &self.system, &self.path) == (other.kind, &other.system, &other.path)
    }
}

/// An entry of a personal folder.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Folder(Folder),
    Target(Target),
}

impl Item {
    /// The name the editor shows.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Folder(folder) => &folder.name,
            Self::Target(target) => &target.label,
        }
    }

    fn as_folder(&self) -> Option<&Folder> {
        match self {
            Self::Folder(folder) => Some(folder),
            Self::Target(_) => None,
        }
    }

    fn as_folder_mut(&mut self) -> Option<&mut Folder> {
        match self {
            Self::Folder(folder) => Some(folder),
            Self::Target(_) => None,
        }
    }
}

/// A personal folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Folder {
    pub name: String,
    pub items: Vec<Item>,
}

impl Folder {
    /// The levels of folders it takes, itself included.
    fn height(&self) -> usize {
        1 + self
            .items
            .iter()
            .filter_map(Item::as_folder)
            .map(Self::height)
            .max()
            .unwrap_or(0)
    }
}

/// A row of the system view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// `SystemData::get_name`.
    pub system: String,
    pub hidden: bool,
}

/// The user's organisation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Home {
    /// The order of the system view; a system missing from it stays after
    /// the one it follows.
    pub rows: Vec<Row>,
    pub folders: Vec<Folder>,
}

impl Home {
    /// The folder at `at`: the index in [`Home::folders`], then in the
    /// items of each folder.
    #[must_use]
    pub fn folder(&self, at: &[usize]) -> Option<&Folder> {
        let (&first, rest) = at.split_first()?;
        rest.iter().try_fold(self.folders.get(first)?, |f, &i| {
            f.items.get(i).and_then(Item::as_folder)
        })
    }

    /// [`Home::folder`], to change it.
    pub fn folder_mut(&mut self, at: &[usize]) -> Option<&mut Folder> {
        let (&first, rest) = at.split_first()?;
        rest.iter().try_fold(self.folders.get_mut(first)?, |f, &i| {
            f.items.get_mut(i).and_then(Item::as_folder_mut)
        })
    }

    /// Every folder: its place and its full name (`A / B`), in order.
    #[must_use]
    pub fn all_folders(&self) -> Vec<(Vec<usize>, String)> {
        fn walk(folder: &Folder, at: &[usize], name: &str, out: &mut Vec<(Vec<usize>, String)>) {
            out.push((at.to_vec(), name.to_owned()));
            for (i, item) in folder.items.iter().enumerate() {
                if let Item::Folder(sub) = item {
                    let at = [at, &[i]].concat();
                    walk(sub, &at, &format!("{name} / {}", sub.name), out);
                }
            }
        }
        let mut out = Vec::new();
        for (i, folder) in self.folders.iter().enumerate() {
            walk(folder, &[i], &folder.name, &mut out);
        }
        out
    }

    /// The folders `item` of the folder at `from` can move to: not where it
    /// is, not inside itself, and within [`MAX_DEPTH`].
    pub fn destinations(&self, from: &[usize], item: usize) -> Vec<(Vec<usize>, String)> {
        let height = self
            .folder(from)
            .and_then(|f| f.items.get(item))
            .and_then(Item::as_folder)
            .map_or(0, Folder::height);
        let itself = [from, &[item]].concat();
        let mut all = self.all_folders();
        all.retain(|(at, _)| {
            at != from && !at.starts_with(&itself) && at.len() + height <= MAX_DEPTH
        });
        all
    }

    /// Moves `item` of the folder at `from` to the end of the folder `to`.
    pub fn move_item(&mut self, from: &[usize], item: usize, to: &[usize]) {
        if self.folder(to).is_none() {
            return;
        }
        let Some(source) = self.folder_mut(from).filter(|f| item < f.items.len()) else {
            return;
        };
        let moved = source.items.remove(item);
        // the indexes after it in that folder went down by one
        let mut to = to.to_vec();
        if to.len() > from.len() && to.starts_with(from) && to[from.len()] > item {
            to[from.len()] -= 1;
        }
        if let Some(folder) = self.folder_mut(&to) {
            folder.items.push(moved);
        }
    }

    /// The document of [`path`].
    fn to_xml(&self) -> Document {
        fn write(folder: &Folder, parent: &mut Element) {
            let node = parent.append_child("folder");
            node.append_attribute("name", folder.name.clone());
            for item in &folder.items {
                match item {
                    Item::Folder(sub) => write(sub, node),
                    Item::Target(target) => {
                        let entry = node.append_child(match target.kind {
                            TargetKind::Game => "game",
                            TargetKind::System => "system",
                            TargetKind::Library => "library",
                        });
                        entry.append_attribute("system", target.system.clone());
                        if !target.path.is_empty() {
                            entry.append_attribute("path", target.path.clone());
                        }
                        entry.append_attribute("name", target.label.clone());
                    }
                }
            }
        }
        let mut doc = Document::new();
        let root = doc.append_child("personalHome");
        let rows = root.append_child("rows");
        for row in &self.rows {
            let node = rows.append_child("row");
            node.append_attribute("system", row.system.clone());
            if row.hidden {
                node.append_attribute("hidden", "true");
            }
        }
        for folder in &self.folders {
            write(folder, root);
        }
        doc
    }

    /// The organisation of a document; what is not understood is left out.
    fn from_xml(doc: &Document) -> Self {
        fn read(node: &Element, depth: usize) -> Option<Folder> {
            let name = node.attribute("name").filter(|n| !n.is_empty())?;
            let items = node
                .elements()
                .filter_map(|e| {
                    let kind = match e.name.as_str() {
                        "folder" if depth < MAX_DEPTH => {
                            return read(e, depth + 1).map(Item::Folder);
                        }
                        "game" => TargetKind::Game,
                        "system" => TargetKind::System,
                        "library" => TargetKind::Library,
                        _ => return None,
                    };
                    let text = |key| e.attribute(key).unwrap_or_default().to_owned();
                    Some(Item::Target(Target {
                        kind,
                        system: text("system"),
                        path: text("path"),
                        label: text("name"),
                    }))
                })
                .collect();
            Some(Folder {
                name: name.to_owned(),
                items,
            })
        }
        let Some(root) = doc.child("personalHome") else {
            return Self::default();
        };
        let rows = root.child("rows").map_or_else(Vec::new, |rows| {
            rows.elements_named("row")
                .filter_map(|e| {
                    Some(Row {
                        system: e.attribute("system")?.to_owned(),
                        hidden: e.attribute("hidden") == Some("true"),
                    })
                })
                .collect()
        });
        Self {
            rows,
            folders: root
                .elements_named("folder")
                .filter_map(|e| read(e, 1))
                .collect(),
        }
    }
}

/// Where Back returns to from an opened target.
struct Origin {
    /// The personal folder's system, and the path of the entry.
    home: SystemDataRef,
    entry: String,
    /// The list opened, and the folder in it (`None`: its top).
    target: SystemDataRef,
    folder: Option<FileDataRef>,
}

#[derive(Default)]
struct State {
    home: Home,
    systems: Vec<SystemDataRef>,
}

thread_local! {
    /// `None` while the option is off.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static ORIGIN: RefCell<Option<Origin>> = const { RefCell::new(None) };
    /// Whether [`ORIGIN`] is set (tested at each Back).
    static HAS_ORIGIN: Cell<bool> = const { Cell::new(false) };
}

/// Whether PERSONAL HOME is on.
#[must_use]
pub fn is_enabled() -> bool {
    settings::get_bool(SETTING)
}

/// The organisation as it is saved (empty while the option is off).
#[must_use]
pub fn home() -> Home {
    STATE.with_borrow(|s| s.as_ref().map(|s| s.home.clone()).unwrap_or_default())
}

/// Reads the file; an unreadable one is kept aside and starts empty.
fn load() -> Home {
    let path = path();
    if !file_system_util::exists(&path) {
        return Home::default();
    }
    let mut doc = Document::new();
    let result = doc.load_file(&path);
    if !result.ok() {
        log::error!("Error parsing \"{path}\": {}", result.description());
        file_system_util::keep_unparseable_copy(&path);
        return Home::default();
    }
    Home::from_xml(&doc)
}

/// Saves `home` and makes it the organisation shown at the next
/// [`apply`]; false when the file could not be written (nothing changes).
#[must_use]
pub fn save(home: Home) -> bool {
    let path = path();
    if !home.to_xml().save_file(&path) {
        log::error!("Could not save the personal home to \"{path}\"");
        return false;
    }
    STATE.with_borrow_mut(|s| s.get_or_insert_default().home = home);
    true
}

/// Ends what [`apply`] made: the personal folders' systems, the rows
/// hidden.
pub fn deinit() {
    forget_origin();
    let Some(state) = STATE.take() else { return };
    for system in &state.systems {
        system.destroy();
    }
    for system in system_data::system_vector() {
        system.set_hidden_on_home(false);
    }
}

/// The end of `update_systems_list`: the personal folders added to the
/// displayed systems (which hold none), then the user's order and hidden
/// rows. Nothing while the option is off. Returns the systems whose view is
/// to be made again.
#[must_use]
pub fn apply() -> Vec<SystemDataRef> {
    if !is_enabled() {
        deinit();
        return Vec::new();
    }
    let mut state = STATE.take().unwrap_or_else(|| State {
        home: load(),
        systems: Vec::new(),
    });
    let mut old = std::mem::take(&mut state.systems);
    let changed = old.clone();
    for folder in &state.home.folders {
        // (the same system while its name stays: the view controller may
        // be showing it)
        let found = old.iter().position(|s| s.get_name() == folder.name);
        let system = found.map_or_else(|| new_system(&folder.name), |i| old.remove(i));
        let root = system.get_root_folder().clone();
        let children = root.get_children().clone();
        for child in children {
            root.remove_child(&child);
        }
        system.get_index().borrow_mut().reset_index();
        fill(folder, &root, &system);
        system.update_displayed_game_count();
        state.systems.push(system);
    }
    for system in &old {
        system.destroy();
    }
    system_data::with_system_vector(|systems| {
        systems.extend(state.systems.iter().cloned());
        arrange(systems, &state.home.rows);
    });
    file_data::data_changed();
    STATE.set(Some(state));
    changed
}

/// The user's order: a system the rows don't name stays after the one it
/// follows. The rows' hidden marks are set on the systems.
fn arrange(systems: &mut Vec<SystemDataRef>, rows: &[Row]) {
    let mut last = 0;
    let mut ranked: Vec<(usize, SystemDataRef)> = Vec::with_capacity(systems.len());
    for system in systems.drain(..) {
        let row = rows.iter().position(|r| r.system == system.get_name());
        system.set_hidden_on_home(row.is_some_and(|i| rows[i].hidden));
        if let Some(i) = row {
            last = i + 1;
        }
        ranked.push((last, system));
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    systems.extend(ranked.into_iter().map(|(_, system)| system));
}

/// The system showing a personal folder.
fn new_system(name: &str) -> SystemDataRef {
    let env = Rc::new(SystemEnvironmentData {
        start_path: String::new(),
        search_extensions: Vec::new(),
        launch_command: String::new(),
        platform_ids: vec![PlatformId::PlatformIgnore],
        mister: None,
        roots: Vec::new(),
    });
    // (the theme's own folder of that name if there is one, as a custom
    // collection's; the `logos` folder gives it a picture)
    let system = SystemData::new_collection(name, name, env, name, true);
    system.set_personal_home();
    system
}

/// The entries of `folder` in `parent`.
fn fill(folder: &Folder, parent: &FileDataRef, system: &SystemDataRef) {
    for item in &folder.items {
        match item {
            Item::Folder(sub) => {
                let path = format!("{}/{}", parent.get_path(), sub.name);
                let node = folder_entry(&path, &sub.name, &sub.name, system);
                parent.add_child(&node);
                fill(sub, &node, system);
            }
            Item::Target(target) => parent.add_child(&target_entry(target, system)),
        }
    }
}

/// A folder entry named `name`, with the user's picture `logo` if any.
fn folder_entry(path: &str, name: &str, logo: &str, system: &SystemDataRef) -> FileDataRef {
    let env = system.get_system_env_data();
    let entry = FileData::new(FileType::Folder, path, env, system);
    {
        let mut md = entry.metadata.borrow_mut();
        md.set("name", name);
        if let Some(image) = user_logos::find(logo) {
            md.set("image", &image);
        }
    }
    entry
}

/// The entry of a shortcut.
fn target_entry(target: &Target, system: &SystemDataRef) -> FileDataRef {
    let missing = || {
        let name = format!("{} ({})", target.label, tr("NOT AVAILABLE"));
        folder_entry(&target_path("missing", target), &name, "", system)
    };
    let Some(owner) = system_named(&target.system) else {
        return missing();
    };
    match target.kind {
        TargetKind::System => {
            let path = target_path("system", target);
            folder_entry(&path, owner.get_full_name(), &target.system, system)
        }
        TargetKind::Game => gamelist::find_file(&owner, &target.path)
            .filter(|f| f.get_type() == FileType::Game)
            .map_or_else(missing, |game| FileData::new_collection(&game, system)),
        TargetKind::Library => gamelist::find_file(&owner, &target.path)
            .filter(|f| f.get_type() == FileType::Folder)
            .map_or_else(missing, |folder| {
                let path = target_path("library", target);
                let entry = folder_entry(&path, &folder.get_name(), "", system);
                let image = folder.get_shown_image_path();
                if !image.is_empty() {
                    entry.metadata.borrow_mut().set("image", &image);
                }
                entry
            }),
    }
}

/// The displayed system or collection `name`.
fn system_named(name: &str) -> Option<SystemDataRef> {
    system_data::with_system_vector(|v| v.iter().find(|s| s.get_name() == name).cloned())
}

/// The entries of the personal folders for the game `file`, with their
/// system.
pub fn entries_of(file: &FileDataRef) -> Vec<(SystemDataRef, FileDataRef)> {
    fn walk(folder: &FileDataRef, source: &FileDataRef, out: &mut Vec<FileDataRef>) {
        for child in folder.get_children().iter() {
            if child.is_collection_file_data() {
                if child.get_source_file_data() == *source {
                    out.push(child.clone());
                }
            } else if child.has_children() {
                walk(child, source, out);
            }
        }
    }
    let source = file.get_source_file_data();
    STATE.with_borrow(|s| {
        let mut out = Vec::new();
        for system in s.iter().flat_map(|s| &s.systems) {
            let mut found = Vec::new();
            walk(system.get_root_folder(), &source, &mut found);
            out.extend(found.into_iter().map(|f| (system.clone(), f)));
        }
        out
    })
}

/// What the entry `folder` of a list opens: the system, and the folder in
/// it (`None`: its top). `None` for any other folder, `Some(None)` when the
/// target is gone.
pub fn target_of(folder: &FileData) -> Option<Option<(SystemDataRef, Option<FileDataRef>)>> {
    let target = folder.get_path().strip_prefix(TARGET_PREFIX)?;
    let target = target.replace(SLASH, "/");
    let (kind, rest) = target.split_once('/').unwrap_or((&target, ""));
    let (name, inner) = match kind {
        "system" => (rest, ""),
        "library" => rest.split_at(rest.find('/').unwrap_or(rest.len())),
        _ => ("", ""),
    };
    Some(system_named(name).and_then(|system| {
        if inner.is_empty() {
            return Some((system, None));
        }
        let folder = gamelist::find_file(&system, inner)?;
        Some((system, Some(folder)))
    }))
}

/// A on the entry `folder` of a list: opens the target it names; false for
/// any other folder.
pub fn open_target(folder: &FileDataRef) -> bool {
    let Some(found) = target_of(folder) else {
        return false;
    };
    let Some((system, inner)) = found else {
        window::defer(|| {
            window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "THIS SHORTCUT IS NOT AVAILABLE: WHAT IT OPENS WAS REMOVED OR IS NOT CONNECTED.",
            ))));
        });
        return true;
    };
    // a system shown inside its group opens there
    let system = if system.is_group_child_system() {
        system.get_parent_group_system()
    } else {
        system
    };
    let origin = Origin {
        home: folder.get_system(),
        entry: folder.get_path().to_owned(),
        target: system.clone(),
        folder: inner.clone(),
    };
    // (the list is handling this input)
    window::defer(move || {
        ORIGIN.set(Some(origin));
        HAS_ORIGIN.set(true);
        let controller = view_controller::get();
        controller.go_to_game_list(&system);
        let first = inner.and_then(|f| f.get_children_list_to_display().first().cloned());
        if let Some(first) = first {
            let view = controller.get_game_list_view(&system);
            view.borrow_mut().set_cursor(&first, false);
        }
    });
    true
}

/// Back in the list of `system` with the folder `open` (`None`: its top):
/// returns to the personal folder it was opened from, on the same entry;
/// false when it was not.
pub fn go_back(system: &SystemDataRef, open: Option<&FileDataRef>) -> bool {
    if !HAS_ORIGIN.get() {
        return false;
    }
    let matches = ORIGIN.with_borrow(|o| {
        o.as_ref()
            .is_some_and(|o| Rc::ptr_eq(&o.target, system) && o.folder.as_ref() == open)
    });
    if !matches {
        return false;
    }
    let Some(origin) = ORIGIN.take() else {
        return false;
    };
    HAS_ORIGIN.set(false);
    window::defer(move || {
        let controller = view_controller::get();
        controller.go_to_game_list(&origin.home);
        if let Some(entry) = find_entry(origin.home.get_root_folder(), &origin.entry) {
            let view = controller.get_game_list_view(&origin.home);
            view.borrow_mut().set_cursor(&entry, false);
        }
    });
    true
}

/// The system view is shown: Back no longer returns to a personal folder.
pub fn forget_origin() {
    if HAS_ORIGIN.replace(false) {
        ORIGIN.set(None);
    }
}

/// The entry of `path` under `folder`.
fn find_entry(folder: &FileDataRef, path: &str) -> Option<FileDataRef> {
    folder.get_children().iter().find_map(|child| {
        if child.get_path() == path {
            Some(child.clone())
        } else if child.has_children() {
            find_entry(child, path)
        } else {
            None
        }
    })
}

/// A name for a new folder of the system view: `wanted` without the
/// characters a path or a list of names gives a meaning to, numbered while
/// a system has it. Empty when nothing is left.
#[must_use]
pub fn free_system_name(wanted: &str, home: &Home) -> String {
    let name = clean_name(wanted);
    if name.is_empty() {
        return name;
    }
    let taken =
        |name: &str| system_named(name).is_some() || home.folders.iter().any(|f| f.name == name);
    numbered(&name, taken)
}

/// The same for a sub-folder of `parent`.
#[must_use]
pub fn free_folder_name(wanted: &str, parent: &Folder) -> String {
    let name = clean_name(wanted);
    if name.is_empty() {
        return name;
    }
    numbered(&name, |name| {
        parent
            .items
            .iter()
            .filter_map(Item::as_folder)
            .any(|f| f.name == name)
    })
}

/// Whether an organisation made elsewhere (the web page) can be saved as
/// it is: names [`free_system_name`] would have given, folders within
/// [`MAX_DEPTH`], a name used once in its place.
#[must_use]
pub fn is_valid(home: &Home) -> bool {
    fn valid(folder: &Folder, depth: usize) -> bool {
        let names: Vec<&str> = folder
            .items
            .iter()
            .filter_map(Item::as_folder)
            .map(|f| f.name.as_str())
            .collect();
        depth <= MAX_DEPTH
            && !folder.name.is_empty()
            && clean_name(&folder.name) == folder.name
            && all_differ(&names)
            && folder
                .items
                .iter()
                .filter_map(Item::as_folder)
                .all(|f| valid(f, depth + 1))
    }
    fn all_differ(names: &[&str]) -> bool {
        names
            .iter()
            .enumerate()
            .all(|(i, n)| !names[..i].contains(n))
    }
    let names: Vec<&str> = home.folders.iter().map(|f| f.name.as_str()).collect();
    all_differ(&names)
        && home.folders.iter().all(|f| valid(f, 1))
        // (a system or a collection already has the name)
        && names
            .iter()
            .all(|n| system_named(n).is_none_or(|s| s.is_personal_home()))
}

fn clean_name(wanted: &str) -> String {
    let kept: String = wanted
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | ';' | ',' | '"' | '=' | '#') && !c.is_control())
        .collect();
    kept.trim().trim_matches('.').to_owned()
}

fn numbered(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    (2..=u32::MAX)
        .map(|n| format!("{name} ({n})"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
